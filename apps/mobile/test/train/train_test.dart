// The Train and Log a routine screens' behaviour: how they word the server's answers, and loading and logging against
// an in-memory server. Every user, session and routine is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/offline/write_queue.dart';
import 'package:pulse/routines/routes.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/time_zone.dart';
import 'package:pulse/train/train_data.dart';
import 'package:pulse/train/train_routes.dart';

import '../routines/samples.dart';
import '../support/time_zone.dart';

/// Friday 18 December 2026, 5:30 pm, local time.
final _now = DateTime(2026, 12, 18, 17, 30);

/// The phone's (invented) time zone.
const _zone = 'Europe/Paris';

MuscleReadinessEntry entry(
  Muscle muscle,
  double readiness, {
  String? last,
  double? sets,
  String? activity,
  DateTime? readyAt,
}) => MuscleReadinessEntry(
  muscle: muscle,
  readiness: readiness,
  band: bandOf(readiness),
  estimated: false,
  lastTrained: last,
  lastSets: sets,
  lastActivity: activity,
  readyAt: readyAt,
);

TrainDay trainDay({
  List<MuscleReadinessEntry>? muscles,
  NextRoutine? next,
  List<GroupSets> groups = const [],
  List<RoutinePreview> previews = const [],
  Insight? weeklyNote,
}) => TrainDay(
  date: '2026-12-18',
  at: _now.toUtc(),
  muscles:
      muscles ??
      [
        entry(
          Muscle.glutes,
          29.4,
          last: '2026-12-16',
          sets: 9,
          readyAt: DateTime(2026, 12, 20, 9),
        ),
        entry(
          Muscle.lowerBack,
          58,
          last: '2026-12-16',
          sets: 3,
          activity: 'RDL',
          readyAt: DateTime(2026, 12, 19, 8),
        ),
        entry(
          Muscle.calves,
          62,
          last: '2026-12-17',
          activity: 'run',
          readyAt: DateTime(2026, 12, 18, 21),
        ),
        entry(Muscle.lats, 88, last: '2026-12-14', sets: 8),
        entry(Muscle.forearms, 100, last: '2026-11-20', sets: 2),
        entry(Muscle.abs, 100),
      ],
  nextRoutine: next,
  weeklySets: WeeklySets(
    from: '2026-12-14',
    to: '2026-12-18',
    growthLow: 10,
    growthHigh: 20,
    groups: groups,
    note: weeklyNote,
  ),
  routines: previews,
  missing: const [],
  unmapped: const [],
);

StrengthSession session(
  String id,
  String date, {
  DateTime? start,
  double minutes = 52,
  String? routineId,
  List<String> suggestions = const [],
  double? avgHr,
  double? kcal,
}) => StrengthSession(
  id: id,
  localDate: date,
  startAt: start ?? DateTime.parse('${date}T18:10:00').toUtc(),
  durationS: minutes * 60,
  avgHrBpm: avgHr,
  energyKcal: kcal,
  sources: const ['garmin'],
  routine: routineId == null
      ? null
      : StrengthSessionRoutine(
          id: routineId,
          name: routineId,
          linkedBy: StrengthSessionRoutineLinkedBy.user,
        ),
  suggestions: [for (final s in suggestions) RoutineRef(id: s, name: s)],
  estimated: true,
);

/// An in-memory pulse-api serving the train day, the routines and the strength sessions.
class FakeTrainTransport implements ApiTransport {
  FakeTrainTransport({
    required this.day,
    required this.routines,
    this.sessions = const [],
  });

  TrainDay day;
  List<Routine> routines;
  List<StrengthSession> sessions;
  final requests = <ApiRequest>[];

  /// Answers nothing, as when the phone is offline.
  bool offline = false;

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    requests.add(request);
    if (offline) throw const NetworkException('connection');
    final path = request.path;
    if (path.startsWith('/api/v1/days/') && path.endsWith('/train')) {
      return _json(day.toJson());
    }
    if (path == '/api/v1/routines') {
      return _json(RoutineList(routines: routines).toJson());
    }
    if (path == '/api/v1/strength-sessions') {
      return _json(StrengthSessionList(sessions: sessions).toJson());
    }
    return ApiResponse(404, jsonEncode({'code': 'not_found', 'message': ''}));
  }

  ApiResponse _json(Map<String, dynamic> body) =>
      ApiResponse(200, jsonEncode(body));
}

/// A write queue that keeps what it was given.
class RecordingQueue implements WriteQueue {
  final writes = <(String, String, Object?)>[];

  @override
  Future<PendingWrite> enqueue(
    String method,
    String path, {
    Object? body,
  }) async {
    writes.add((method, path, body));
    return PendingWrite(
      id: 'w${writes.length}',
      accountId: 'a1',
      method: method,
      path: path,
      body: body,
      createdAt: _now.toUtc(),
    );
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// The invented account the screens are signed in as.
final _session = StoredSession(
  server: Uri.parse('https://pulse.example.com'),
  session: Session(
    tokenType: 'Bearer',
    accessToken: 'access-1',
    accessExpiresAt: DateTime.utc(2026, 12, 18, 18),
    refreshToken: 'refresh-1',
    refreshExpiresAt: DateTime.utc(2027, 2, 1),
    deviceId: 'dev-1',
    account: Account(
      id: 'acct-1',
      email: 'lifter@example.com',
      isAdmin: false,
      createdAt: DateTime.utc(2026, 1, 5),
    ),
  ),
);

Future<GoRouter> pumpTrain(
  WidgetTester tester,
  FakeTrainTransport server, {
  String location = TrainRoutes.train,
  RecordingQueue? queue,
  MemoryJsonStore? store,
  DateTime? now,
}) async {
  tester.view
    ..physicalSize = const Size(390, 2400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(path: '/', builder: (context, state) => const Scaffold()),
      trainRoute(),
      GoRoute(
        path: RoutineRoutes.list,
        builder: (context, state) => const Scaffold(body: Text('Routines')),
        routes: [
          GoRoute(
            path: 'new',
            builder: (context, state) =>
                const Scaffold(body: Text('New routine')),
          ),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiProvider.overrideWithValue(PulseApi(server)),
        clockProvider.overrideWithValue(() => now ?? _now),
        sessionStoreProvider.overrideWithValue(MemorySessionStore(_session)),
        jsonStoreProvider.overrideWithValue(store ?? MemoryJsonStore()),
        writeQueueProvider.overrideWithValue(queue ?? RecordingQueue()),
        timeZoneProvider.overrideWithValue(const FixedTimeZone(_zone)),
      ],
      child: MaterialApp.router(
        theme: pulseTheme(Brightness.dark),
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

void main() {
  group('wording', () {
    test('days near today are weekdays, farther ones dates', () {
      expect(shortDay(DateTime(2026, 12, 18), _now), 'Today');
      expect(shortDay(DateTime(2026, 12, 16), _now), 'Wed');
      expect(shortDay(DateTime(2026, 12, 20), _now), 'Sun');
      expect(shortDay(DateTime(2026, 12, 9), _now), '9 Dec');
    });

    test('a muscle is ready tonight, tomorrow, on a weekday, or already', () {
      expect(readyWhen(null, _now), 'Ready');
      expect(readyWhen(DateTime(2026, 12, 18, 12), _now), 'Ready');
      expect(readyWhen(DateTime(2026, 12, 18, 21), _now), 'Tonight');
      expect(
        readyWhen(DateTime(2026, 12, 18, 16), DateTime(2026, 12, 18, 9)),
        'Today',
      );
      expect(readyWhen(DateTime(2026, 12, 19, 8), _now), 'Tomorrow');
      expect(readyWhen(DateTime(2026, 12, 20, 9), _now), 'Sun');
    });

    test('a muscle line names its sets, its one exercise or its cardio', () {
      final day = trainDay();
      expect(muscleLine(day.muscles[0], _now), 'Wed · 9 sets · ready Sun');
      expect(muscleLine(day.muscles[1], _now), 'Wed · RDL · ready Tomorrow');
      expect(muscleLine(day.muscles[2], _now), 'Run Thu · ready Tonight');
      expect(muscleLine(day.muscles[3], _now), 'Mon · 8 sets · Ready');
    });

    test('routine rows say when they were last done', () {
      final today = DateTime(2026, 12, 18);
      expect(lastDoneWhen(DateTime(2026, 12, 18), today), 'today');
      expect(lastDoneWhen(DateTime(2026, 12, 17), today), 'yesterday');
      expect(lastDoneWhen(DateTime(2026, 12, 13), today), '5 days ago');
      expect(lastDoneWhen(DateTime(2026, 11, 30), today), '30 Nov');
    });

    test('a session counts at its length against the usual, within bounds', () {
      expect(setsScale(52, 55), 95);
      expect(setsScale(20, 60), 70);
      expect(setsScale(90, 50), 130);
      expect(setsScale(52, null), isNull);
    });

    test('a warning names the group that is not ready', () {
      expect(notReadyTag([Muscle.quads, Muscle.glutes]), 'Legs not ready');
      expect(notReadyTag([Muscle.chest]), 'Chest not ready');
      expect(notReadyTag([Muscle.chest, Muscle.quads]), 'Muscles not ready');
    });
  });

  group('offline', () {
    test('says when the cached day was fetched, with the day once past', () {
      final fetched = DateTime(2026, 12, 18, 6, 58);
      expect(offlineLabel(fetched, _now, clock12h: true), 'Offline · 6:58 am');
      expect(offlineLabel(fetched, _now, clock12h: false), 'Offline · 06:58');
      expect(
        offlineLabel(fetched, DateTime(2026, 12, 20, 9), clock12h: true),
        'Offline · Fri 6:58 am',
      );
    });
  });

  group('the Train view', () {
    test('lists the muscles trained in two weeks, maps all of them', () {
      final view = trainView(trainDay(), sampleRoutines, _now);
      expect(view.muscles.map((m) => m.readiness), [29, 58, 62, 88, 100, 100]);
      expect(view.listed.map((m) => m.muscle), [
        Muscle.glutes,
        Muscle.lowerBack,
        Muscle.calves,
        Muscle.lats,
      ]);
      expect(view.routineCount, sampleRoutines.length);
      expect(view.next, isNull);
      expect(view.weekly, isNull);
    });

    test('shows the next routine with its template', () {
      final view = trainView(
        trainDay(
          next: const NextRoutine(
            routineId: 'r-pull-b',
            name: 'Pull B',
            estStrain: 6.6,
            advice: Insight(
              text: 'Every muscle it trains is ready.',
              basedOn: [InsightBasis.muscleReadiness, InsightBasis.routine],
            ),
          ),
        ),
        sampleRoutines,
        _now,
      );
      expect(view.next!.strain, '7');
      expect(view.next!.note, 'Every muscle it trains is ready.');
      expect(view.next!.exercises.first, ('Weighted pull-up', '4 × 6 · RIR 2'));
    });

    test('an exercise with its own RIR shows it', () {
      final pull = sampleRoutines.firstWhere((r) => r.id == 'r-pull-b');
      final own = [
        routine('r-pull-b', 'Pull B', pull.usualMinutes, [
          RoutineExercise.fromJson({...pull.exercises[0].toJson(), 'rir': 1}),
          ...pull.exercises.skip(1),
        ]),
      ];
      final view = trainView(
        trainDay(
          next: const NextRoutine(routineId: 'r-pull-b', name: 'Pull B'),
        ),
        own,
        _now,
      );
      expect(view.next!.exercises.take(2), [
        ('Weighted pull-up', '4 × 6 · RIR 1'),
        ('Chest-supported row', '4 × 10 · RIR 2'),
      ]);
      final option = logRoutineView(
        session('garmin:9', '2026-12-18'),
        own,
        null,
        const [],
        _now,
      ).options.single;
      expect(option.rirNote, 'RIR per exercise');
      expect(option.exercises.first, ('Weighted pull-up', '4 × 6 · RIR 1'));
    });

    test('shows the server\'s note on the growth range', () {
      final view = trainView(
        trainDay(
          groups: const [
            GroupSets(group: MuscleGroup.chest, sets: 16),
            GroupSets(group: MuscleGroup.hamstrings, sets: 6),
            GroupSets(group: MuscleGroup.glutes, sets: 9.5),
          ],
          weeklyNote: const Insight(
            text: 'Hamstrings and glutes are under the growth range.',
            basedOn: [InsightBasis.weeklySets],
          ),
        ),
        sampleRoutines,
        _now,
      );
      expect(view.weekly!.groups, [
        ('Chest', 16.0),
        ('Hams', 6.0),
        ('Glutes', 9.5),
      ]);
      expect(
        view.weekly!.note,
        'Hamstrings and glutes are under the growth range.',
      );
    });
  });

  group('the Log a routine view', () {
    final history = [
      session('garmin:1', '2026-12-13', routineId: 'r-pull-b'),
      session('garmin:2', '2026-12-15', routineId: 'r-push-a'),
      session('garmin:3', '2026-12-16', routineId: 'r-legs-a'),
    ];
    final now = session(
      'garmin:4',
      '2026-12-18',
      start: DateTime(2026, 12, 18, 18, 10),
      suggestions: ['r-pull-b', 'r-push-a'],
    );
    final day = trainDay(
      previews: const [
        RoutinePreview(
          routineId: 'r-legs-a',
          name: 'Legs A',
          notReady: [Muscle.quads, Muscle.glutes],
          after: [],
        ),
        RoutinePreview(
          routineId: 'r-pull-b',
          name: 'Pull B',
          notReady: [],
          after: [
            MuscleAfter(
              muscle: Muscle.biceps,
              readiness: 63,
              range: ReadinessRange(low: 54, high: 72),
            ),
            MuscleAfter(muscle: Muscle.lats, readiness: 59.2),
            MuscleAfter(muscle: Muscle.upperBack, readiness: 61),
            MuscleAfter(muscle: Muscle.rearDelts, readiness: 80),
          ],
        ),
      ],
    );

    test('puts the suggestions first and tags each routine', () {
      final view = logRoutineView(now, sampleRoutines, day, [
        ...history,
        now,
      ], _now);
      expect(view.source, 'Garmin');
      expect(view.title, 'Strength training · 6:10–7:02 pm');
      expect(view.detail, '52 min');
      expect(view.options.map((o) => (o.name, o.tag)), [
        ('Pull B', 'Likely'),
        ('Push A', 'Also likely'),
        ('Legs A', 'Legs not ready'),
        ('Upper C', 'Rare'),
        ('Full body', 'Rare'),
      ]);
      expect(view.options[0].sub, 'Last done 5 days ago · usual 55 min');
      expect(view.options[3].sub, 'Not done yet · usual 50 min');
      expect(view.options[0].rirNote, 'RIR assumed 2');
      expect(view.options[0].exercises.first, ('Weighted pull-up', '4 × 6'));
    });

    test('words the session\'s heart rate and energy when it has them', () {
      final watched = session(
        'garmin:5',
        '2026-12-18',
        start: DateTime(2026, 12, 18, 18, 10),
        avgHr: 117.6,
        kcal: 310.2,
      );
      expect(
        logRoutineView(watched, sampleRoutines, day, history, _now).detail,
        '52 min · avg HR 118 · 310 kcal',
      );
    });

    test('counts the sets at the server\'s scale for the session', () {
      final scaled = trainDay(
        previews: const [
          RoutinePreview(
            routineId: 'r-pull-b',
            name: 'Pull B',
            scale: 0.945,
            notReady: [],
            after: [],
          ),
        ],
      );
      final view = logRoutineView(now, sampleRoutines, scaled, history, _now);
      expect(view.options[0].scale, 95, reason: 'the server\'s');
      // Without the server's preview, the same rule on the phone.
      expect(view.options[1].scale, setsScale(52, 50));
    });

    test('shows the three lowest muscles after the session', () {
      final view = logRoutineView(now, sampleRoutines, day, history, _now);
      final after = view.options[0].after;
      expect(after.map((a) => (a.name, a.readiness, a.low, a.high)), [
        ('Lats', 59, null, null),
        ('Upper back', 61, null, null),
        ('Biceps', 63, 54, 72),
      ]);
    });

    test('logs the latest session without a routine', () {
      expect(sessionToLog([...history, now], null)?.id, 'garmin:4');
      expect(sessionToLog(history, null)?.id, 'garmin:3');
      expect(sessionToLog(history, 'garmin:1')?.id, 'garmin:1');
      expect(sessionToLog(const [], null), isNull);
    });
  });

  group('the screens', () {
    testWidgets('Train loads the day and opens Log a routine and Routines', (
      tester,
    ) async {
      final server = FakeTrainTransport(
        day: trainDay(
          next: const NextRoutine(routineId: 'r-pull-b', name: 'Pull B'),
        ),
        routines: sampleRoutines,
      );
      final router = await pumpTrain(tester, server);
      expect(
        server.requests.map((r) => r.path),
        contains('/api/v1/days/2026-12-18/train'),
      );
      expect(find.text('Pull B'), findsOneWidget);
      expect(find.text('Wed · 9 sets · ready Sun'), findsOneWidget);
      expect(find.text('Forearms'), findsNothing);

      await tester.tap(find.text('Log as done'));
      await tester.pumpAndSettle();
      expect(router.state.uri.path, '/train/log');

      router.pop();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Routines'));
      await tester.pumpAndSettle();
      expect(router.state.uri.path, RoutineRoutes.list);
    });

    testWidgets('offline, Train shows the last readiness and when it is from', (
      tester,
    ) async {
      final store = MemoryJsonStore();
      final server = FakeTrainTransport(
        day: trainDay(
          next: const NextRoutine(routineId: 'r-pull-b', name: 'Pull B'),
        ),
        routines: sampleRoutines,
      );
      await pumpTrain(tester, server, store: store);
      expect(find.textContaining('Offline'), findsNothing);

      // Later that evening, with no connection.
      server.offline = true;
      await tester.pumpWidget(const SizedBox());
      await pumpTrain(
        tester,
        server,
        store: store,
        now: _now.add(const Duration(hours: 2)),
      );
      expect(find.text("Couldn't load your muscle readiness"), findsNothing);
      expect(find.text('Pull B'), findsOneWidget);
      expect(find.text('Wed · 9 sets · ready Sun'), findsOneWidget);
      expect(find.text('Offline · 17:30'), findsOneWidget);
    });

    testWidgets('offline with nothing cached, Train says it could not load', (
      tester,
    ) async {
      final server = FakeTrainTransport(
        day: trainDay(),
        routines: sampleRoutines,
      )..offline = true;
      await pumpTrain(tester, server);
      expect(find.text("Couldn't load your muscle readiness"), findsOneWidget);
    });

    testWidgets('Log a routine queues the pick and confirms it', (
      tester,
    ) async {
      final queue = RecordingQueue();
      final server = FakeTrainTransport(
        day: trainDay(),
        routines: sampleRoutines,
        sessions: [
          session('garmin:3', '2026-12-16', routineId: 'r-legs-a'),
          session(
            'garmin:4',
            '2026-12-18',
            suggestions: ['r-pull-b', 'r-push-a'],
          ),
        ],
      );
      await pumpTrain(
        tester,
        server,
        location: TrainRoutes.log(),
        queue: queue,
      );
      expect(find.text('Log Pull B'), findsOneWidget);

      await tester.tap(find.text('Push A'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Log Push A'));
      await tester.pumpAndSettle();

      expect(queue.writes, hasLength(1));
      final (method, path, body) = queue.writes.single;
      expect(method, 'PUT');
      expect(path, '/api/v1/strength-sessions/garmin%3A4/routine');
      expect((body! as Map)['routine_id'], 'r-push-a');
      // Dated in the phone's own zone, as is every read.
      expect((body as Map)['time_zone'], _zone);
      // The routines and the user's settings aren't dated, so they carry no zone.
      const undated = {'/api/v1/routines', '/api/v1/settings'};
      final zoned = [
        for (final r in server.requests)
          if (!undated.contains(r.path)) r.query['time_zone'],
      ];
      expect(zoned, isNotEmpty);
      expect(zoned, everyElement(_zone));
      // Log a routine's previews are of the session being logged (Train's own, beneath it, of none).
      expect(
        server.requests
            .where((r) => r.path.endsWith('/train'))
            .map((r) => r.query['session_id']),
        contains('garmin:4'),
      );
      expect(find.text('Push A logged · readiness updated'), findsOneWidget);
    });

    testWidgets('Log a routine says so when there is no session', (
      tester,
    ) async {
      final server = FakeTrainTransport(
        day: trainDay(),
        routines: sampleRoutines,
        sessions: [session('garmin:1', '2026-12-10', routineId: 'r-pull-b')],
      );
      await pumpTrain(tester, server, location: TrainRoutes.log());
      expect(find.text('No strength session to log'), findsOneWidget);
    });
  });
}
