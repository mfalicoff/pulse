// Today's behaviour: how it words the server's day, what it says when a score is missing, and the cached day it shows
// offline. Every user and value is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/notifications/inbox_screen.dart';
import 'package:pulse/scores/score_routes.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/today/today_data.dart';
import 'package:pulse/today/today_screen.dart';
import 'package:pulse/workouts/workout_routes.dart';

import '../support/fake_server.dart';
import 'samples.dart';

/// A day with nothing recorded: every score with its status and no value.
Day emptyDay() => const Day(
  date: '2026-12-18',
  recovery: RecoverySummary(
    status: RecoveryStatus.unavailable,
    missing: [RecoveryInput.hrv, RecoveryInput.restingHr, RecoveryInput.sleep],
  ),
  strain: StrainSummary(strain: 0, missing: [StrainSummaryMissingItem.steps]),
  sleep: SleepSummary(status: SleepStatus.noSleep, needS: 8 * 3600),
  fuel: FuelSummary(provisional: true, missing: [FuelMissing.food]),
  muscles: MuscleSummary(rest: []),
  timeline: [],
);

void main() {
  group('wording', () {
    test('the sample day reads as the card does', () {
      final view = todayView(sampleDay(), clock12h: true);
      expect(longDate(view.date), 'Friday 18 December');
      expect(view.syncLabel, 'Synced 6:58 am');
      expect(view.recovery.score, 82);
      expect(view.recovery.title, 'Ready to push');
      expect(
        [for (final s in view.recovery.stats) (s.value, s.label)],
        [('58 ms', 'HRV'), ('50 bpm', 'Resting HR'), ('7:56', 'Asleep')],
      );
      expect(view.recovery.stats[0].change!.text, '+6%');
      expect(view.recovery.stats[0].change!.good, isTrue);
      expect(view.recovery.stats[1].change!.text, '−2');
      expect(view.recovery.stats[1].change!.good, isTrue);
      expect(view.strain.value, '6.8');
      expect(view.strain.fill, closeTo(6.83 / 21, 1e-9));
      expect(view.strain.caption, 'Target 14–18');
      expect(view.sleep.caption, '7:56 of 8:10 need');
      expect(view.fuel.caption, '1,840 of 2,450 kcal');
      expect(view.muscles.value, '64');
      expect(view.muscles.caption, 'Legs need rest');
      expect(
        [for (final e in view.timeline) (e.title, e.subtitle, e.value, e.unit)],
        [
          ('Sleep', '11:02 pm – 6:58 am', '88', 'sleep'),
          ('Breakfast, lunch', 'from MacroFactor · 2 meals', '1,840', 'kcal'),
          ('Easy walk', '12:40 pm · 34 min · Garmin', '3.1', 'strain'),
        ],
      );
    });

    test('meals are named from their type, else their time of day', () {
      TimelineMeal at(int hour, [String? type]) => TimelineMeal(
        startAt: DateTime(2026, 12, 18, hour, 15).toUtc(),
        mealType: type,
      );
      expect(mealNames(const []), isNull);
      expect(mealNames([at(8), at(13)]), 'Breakfast, lunch');
      expect(
        mealNames([at(3), at(10), at(11), at(15), at(16), at(19), at(22)]),
        'Snack, breakfast, lunch, dinner',
      );
      expect(
        mealNames([at(9, 'lunch'), at(15, 'dinner'), at(23, 'brunch')]),
        'Lunch, dinner, snack',
        reason: 'the type wins; a type the app does not know falls back',
      );
    });

    test('a meal with no times keeps the counted titles', () {
      final day = sampleDay().toJson();
      final timeline = [
        for (final item
            in (day['timeline'] as List).cast<Map<String, dynamic>>())
          {...item}..remove('meal_details'),
      ];
      final view = todayView(
        Day.fromJson({...day, 'timeline': timeline}),
        clock12h: true,
      );
      expect(view.timeline[1].title, 'Meals');
    });

    test('a 24-hour clock writes times without am and pm', () {
      final view = todayView(sampleDay());
      expect(view.syncLabel, 'Synced 06:58');
      expect(view.timeline.first.subtitle, '23:02 – 06:58');
    });

    test('a worse HRV and a higher resting heart rate are not good', () {
      final day = sampleDay();
      final view = todayView(
        Day.fromJson({
          ...day.toJson(),
          'recovery': {
            ...day.recovery.toJson(),
            'hrv_change_pct': -12.4,
            'resting_hr_change': 3.2,
          },
        }),
      );
      expect(view.recovery.stats[0].change!.text, '−12%');
      expect(view.recovery.stats[0].change!.good, isFalse);
      expect(view.recovery.stats[1].change!.text, '+3');
      expect(view.recovery.stats[1].change!.good, isFalse);
    });

    test(
      'the server\'s insights are the For you cards, linked to their screens',
      () {
        final day = sampleDay();
        final view = todayView(
          Day.fromJson({
            ...day.toJson(),
            'insights': [
              {
                'id': 'recovery_target',
                'domain': 'recovery',
                'title': 'Good day to push',
                'text': 'Recovery is 82 and form is +4. Aim for strain 14–18.',
                'based_on': ['recovery', 'training_load'],
                'link': 'recovery',
              },
              {
                'id': 'muscle_rest',
                'domain': 'muscle',
                'title': 'Rest your quads',
                'text': 'Quads at 35% after Monday’s session; ready Sunday.',
                'based_on': ['muscle_readiness'],
                'link': 'train',
              },
              {
                'id': 'fuel_to_go',
                'domain': 'fuel',
                'title': 'Carbs to go',
                'text': '188 g of today’s 290–400 g carbohydrate so far.',
                'based_on': ['food'],
                'link': 'fuel',
              },
            ],
          }),
        );
        expect(
          [
            for (final i in view.insights)
              (i.domain, i.icon, i.title, i.action, i.route),
          ],
          [
            (
              TodayDomain.recovery,
              PulseIcon.flame,
              'Good day to push',
              'See why',
              '/recovery?date=${day.date}',
            ),
            (
              TodayDomain.muscle,
              PulseIcon.body,
              'Rest your quads',
              'Open muscle map',
              '/train',
            ),
            (TodayDomain.fuel, PulseIcon.fuel, 'Carbs to go', null, null),
          ],
        );
        expect(view.insights.first.body, startsWith('Recovery is 82'));
      },
    );

    test('each score says what it is missing on an empty day', () {
      final view = todayView(emptyDay());
      expect(view.syncLabel, isNull);
      expect(view.recovery.score, isNull);
      expect(view.recovery.title, 'No night recorded');
      expect([for (final s in view.recovery.stats) s.value], ['–', '–', '–']);
      expect(view.strain.value, '0.0');
      expect(view.strain.caption, 'No steps yet');
      expect(view.sleep.value, '–');
      expect(view.sleep.caption, 'No night recorded');
      expect(view.fuel.value, '–');
      expect(view.fuel.caption, 'No food logged');
      expect(view.muscles.value, '–');
      expect(view.muscles.caption, 'No training logged');
      expect(view.timeline, isEmpty);
      expect(view.insights, isEmpty);
    });

    test('calibrating scores say so', () {
      final view = todayView(
        Day.fromJson({
          ...emptyDay().toJson(),
          'recovery': {'status': 'calibrating', 'missing': <String>[]},
          'sleep': {'status': 'calibrating', 'need_s': 28800},
        }),
      );
      expect(view.recovery.title, 'Calibrating');
      expect(view.sleep.caption, 'Calibrating');
    });

    test('resting muscles are named, or grouped by region', () {
      expect(restingWords([]), isNull);
      expect(restingWords([Muscle.quads]), 'Quads');
      expect(restingWords([Muscle.quads, Muscle.calves]), 'Legs');
      expect(restingWords([Muscle.chest, Muscle.quads]), 'Upper body and legs');
      expect(
        restingWords([Muscle.chest, Muscle.abs, Muscle.quads]),
        'Upper body, core and legs',
      );
    });

    test('daily food totals without a time, and activities without a name', () {
      final view = todayView(
        Day.fromJson({
          ...emptyDay().toJson(),
          'timeline': [
            {
              'kind': 'meals',
              'sources': ['macrofactor'],
              'energy_kcal': 2104.4,
            },
            {
              'kind': 'activity',
              'sources': ['health_connect'],
              'activity': {
                'id': 'health_connect:9',
                'sport': 'bike',
                'type_key': 'indoor_cycling',
                'start_at': '2026-12-18T17:00:00Z',
                'utc_offset_min': 60,
                'duration_s': 3600,
                'sources': ['health_connect'],
                'tss': 60,
                'tss_method': 'heart_rate',
                'strain': 11.04,
              },
            },
          ],
        }),
      );
      expect(
        [for (final e in view.timeline) (e.title, e.subtitle, e.value)],
        [
          ('Food', 'from MacroFactor · daily total', '2,104'),
          ('Indoor cycling', '18:00 · 60 min · Health Connect', '11.0'),
        ],
      );
    });
  });

  group('the screen', () {
    late TestClock clock;
    late FakePulseServer server;
    late Day day;

    setUp(() {
      clock = TestClock();
      server = FakePulseServer(now: clock.call);
      day = sampleDay();
      server.route = (request, account) =>
          request.url.path.startsWith('/api/v1/days/')
          ? http.Response(
              jsonEncode(day.toJson()),
              200,
              headers: {'content-type': 'application/json'},
            )
          : null;
    });

    Future<ProviderContainer> pump(
      WidgetTester tester, {
      GoRouter? router,
    }) async {
      tester.view
        ..physicalSize = const Size(390, 1800)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      // The hero's glow breathes forever with full motion; at rest the frames settle.
      tester.platformDispatcher.accessibilityFeaturesTestValue =
          const FakeAccessibilityFeatures(disableAnimations: true);
      addTearDown(
        tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
      );
      final container = testContainer(
        server: server,
        clock: clock,
        store: MemoryJsonStore(),
      );
      addTearDown(container.dispose);
      await container.read(authProvider.future);
      await container
          .read(authProvider.notifier)
          .chooseServer('pulse.example.com');
      await container
          .read(authProvider.notifier)
          .signIn(email: 'runner@example.com', password: 'correct horse');
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: router == null
              ? MaterialApp(
                  theme: pulseTheme(Brightness.dark),
                  home: const TodayRoute(),
                )
              : MaterialApp.router(
                  theme: pulseTheme(Brightness.dark),
                  routerConfig: router,
                ),
        ),
      );
      await tester.pumpAndSettle();
      return container;
    }

    testWidgets('shows the day from the server', (tester) async {
      await pump(tester);
      expect(find.text('82'), findsOneWidget);
      expect(find.text('Ready to push'), findsOneWidget);
      expect(find.text('Synced 06:58'), findsOneWidget);
      expect(find.text('Easy walk'), findsOneWidget);
      // No insights from the server yet: no "For you".
      expect(find.text('For you'), findsNothing);
      final asked = server.requests.lastWhere(
        (r) => r.url.path.startsWith('/api/v1/days/'),
      );
      expect(asked.url.path, '/api/v1/days/2026-03-02');
    });

    testWidgets('the bell shows unread notifications and opens the inbox', (
      tester,
    ) async {
      var opened = false;
      final dayRoute = server.route!;
      server.route = (request, account) {
        if (request.url.path != '/api/v1/notifications') {
          return dayRoute(request, account);
        }
        return http.Response(
          jsonEncode({
            'notifications': [
              {
                'id': 'n1',
                'kind': 'garmin',
                'title': 'Invented title',
                'body': 'Invented body',
                'created_at': '2026-03-02T05:00:00Z',
                if (opened) 'opened_at': '2026-03-02T06:00:00Z',
              },
            ],
          }),
          200,
          headers: {'content-type': 'application/json'},
        );
      };
      final router = GoRouter(
        routes: [
          GoRoute(path: '/', builder: (context, state) => const TodayRoute()),
          GoRoute(
            path: InboxRoutes.inbox,
            builder: (context, state) => const Text('inbox'),
          ),
        ],
      );
      addTearDown(router.dispose);
      await pump(tester, router: router);

      expect(find.bySemanticsLabel('Inbox, unread notifications'), findsOne);
      await tester.tap(find.bySemanticsLabel('Inbox, unread notifications'));
      await tester.pumpAndSettle();
      expect(find.text('inbox'), findsOneWidget);

      // Read in the inbox: back on Today the dot is gone.
      opened = true;
      router.pop();
      await tester.pumpAndSettle();
      expect(find.bySemanticsLabel('Inbox'), findsOne);
      expect(
        find.bySemanticsLabel('Inbox, unread notifications'),
        findsNothing,
      );
    });

    testWidgets(
      'the recovery card and the strain and sleep tiles open their details for the day',
      (tester) async {
        final router = GoRouter(
          routes: [
            GoRoute(path: '/', builder: (context, state) => const TodayRoute()),
            for (final path in [
              ScoreRoutes.recovery,
              ScoreRoutes.strain,
              ScoreRoutes.sleep,
            ])
              GoRoute(
                path: path,
                builder: (context, state) => Text('opened ${state.uri}'),
              ),
          ],
        );
        addTearDown(router.dispose);
        await pump(tester, router: router);

        for (final (label, path) in [
          ('Recovery 82', ScoreRoutes.recovery),
          ('Strain', ScoreRoutes.strain),
          ('Sleep', ScoreRoutes.sleep),
        ]) {
          await tester.tap(find.bySemanticsLabel(RegExp('^$label')).first);
          await tester.pumpAndSettle();
          expect(find.text('opened $path?date=${day.date}'), findsOneWidget);
          router.pop();
          await tester.pumpAndSettle();
        }
      },
    );

    testWidgets('an activity on the timeline opens its workout for the day', (
      tester,
    ) async {
      final router = GoRouter(
        routes: [
          GoRoute(path: '/', builder: (context, state) => const TodayRoute()),
          GoRoute(
            path: '/workouts/:id',
            builder: (context, state) => Text('opened ${state.uri}'),
          ),
        ],
      );
      addTearDown(router.dispose);
      await pump(tester, router: router);
      await tester.ensureVisible(find.text('Easy walk'));
      await tester.tap(find.text('Easy walk'));
      await tester.pumpAndSettle();
      expect(
        find.text('opened ${WorkoutRoutes.detail('garmin:1001', day.date)}'),
        findsOneWidget,
      );
    });

    testWidgets('offline, shows the cached day with when it was fetched', (
      tester,
    ) async {
      final container = await pump(tester);
      final fetched = clock.value;
      clock.advance(const Duration(hours: 2));
      server.offline = true;
      container.invalidate(todayProvider);
      await tester.pumpAndSettle();

      expect(find.text('82'), findsOneWidget);
      expect(
        find.text('Offline · ${clockTime(fetched.toLocal(), clock12h: false)}'),
        findsOneWidget,
      );
    });

    testWidgets('sync asks for a Garmin sync and reloads the day', (
      tester,
    ) async {
      await pump(tester);
      day = Day.fromJson({
        ...day.toJson(),
        'strain': {...day.strain.toJson(), 'strain': 9.4},
      });
      await tester.tap(find.bySemanticsLabel('Sync now'));
      await tester.pumpAndSettle();

      expect(
        server.requests.any((r) => r.url.path == '/api/v1/garmin/sync'),
        isTrue,
      );
      expect(find.text('9.4'), findsOneWidget);
    });

    testWidgets('without the server or a cached day, says so', (tester) async {
      server.route = (request, account) =>
          request.url.path.startsWith('/api/v1/days/')
          ? http.Response(
              jsonEncode({'code': 'invalid_request', 'message': 'No.'}),
              400,
              headers: {'content-type': 'application/json'},
            )
          : null;
      await pump(tester);
      expect(find.text("Couldn't load today"), findsOneWidget);
      expect(find.text('Try again'), findsOneWidget);
    });
  });
}
