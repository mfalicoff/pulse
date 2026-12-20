// The Recovery, Strain and Sleep screens' behaviour: how they word and place the server's answers, and loading
// against an in-memory server. Every user, night and activity is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/scores/score_data.dart';
import 'package:pulse/scores/score_routes.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/widgets/pulse_tab_bar.dart';

/// Friday 18 December 2026, 3:30 pm, local time.
final _now = DateTime(2026, 12, 18, 15, 30);

List<String> _dates(int n) => [
  for (var i = n - 1; i >= 0; i--)
    _iso(DateTime(2026, 12, 18).subtract(Duration(days: i))),
];

String _iso(DateTime d) =>
    '${d.year}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';

DaySeries _series(
  List<double?> values, {
  double? low,
  double? high,
  double? baseline,
}) {
  final dates = _dates(values.length);
  return DaySeries(
    days: [
      for (final (i, v) in values.indexed) DayValue(date: dates[i], value: v),
    ],
    low: low,
    high: high,
    baseline: baseline,
  );
}

RecoveryDay recoveryDay({
  RecoveryStatus status = RecoveryStatus.scored,
  List<RecoveryMissing> missing = const [],
}) => RecoveryDay(
  date: '2026-12-18',
  status: status,
  score: status == RecoveryStatus.scored ? 82 : null,
  level: status == RecoveryStatus.scored ? RecoveryLevel.green : null,
  title: 'Green: ready to train',
  reason: 'HRV, sleep and resting HR are all normal.',
  strainTarget: status == RecoveryStatus.scored
      ? const StrainTarget(low: 14, high: 18)
      : null,
  components: status == RecoveryStatus.scored
      ? const [
          RecoveryComponent(
            input: RecoveryInput.hrv,
            z: 0.9,
            weight: 0.5,
            value: 58,
          ),
          RecoveryComponent(
            input: RecoveryInput.restingHr,
            z: 0.6,
            weight: 0.2,
            value: 50,
          ),
          RecoveryComponent(
            input: RecoveryInput.sleep,
            z: 0.2,
            weight: 0.2,
            value: 28560,
          ),
          RecoveryComponent(
            input: RecoveryInput.stress,
            z: -0.4,
            weight: 0.1,
            value: 31,
          ),
        ]
      : const [],
  missing: missing,
  caps: const [],
  signals: const [],
  hrv: _series(
    [49, 52, null, 44, 50, 53, 55, 51, 46, 48, 53, 56, 55, 58],
    low: 47,
    high: 56,
    baseline: 54.7,
  ),
  restingHr: _series(
    [52, 51, 53, 55, 52, 51, 50, 51, 54, 53, 51, 50, 51, 50],
    low: 50,
    high: 53,
    baseline: 52,
  ),
  history: [
    for (final (i, d) in _dates(7).indexed)
      RecoveryHistoryDay(
        date: d,
        status: RecoveryStatus.scored,
        score: [71, 64, 38, 55, 69, 74, 82][i],
      ),
  ],
);

DayActivity _walk() => DayActivity(
  id: 'garmin:101',
  sport: 'other',
  typeKey: 'walking',
  name: 'Easy walk',
  startAt: DateTime.utc(2026, 12, 18, 17, 40),
  utcOffsetMin: -300,
  durationS: 34 * 60,
  avgHr: 104,
  sources: const ['garmin'],
  tss: 20,
  tssMethod: TssMethod.heartRate,
  strain: 3.1,
);

StrainDay strainDay({
  double? steps = 6420,
  TrainingLoadState? state = TrainingLoadState.building,
}) => StrainDay(
  date: '2026-12-18',
  strain: 6.8,
  target: const StrainTarget(low: 14, high: 18),
  tss: 40,
  steps: steps,
  stepsTss: 6,
  missing: steps == null ? const [StrainDayMissingItem.steps] : const [],
  activities: [_walk()],
  throughDay: [
    StrainPoint(at: DateTime(2026, 12, 18, 9), strain: 1.2),
    StrainPoint(at: DateTime(2026, 12, 18, 13, 14), strain: 6.8),
  ],
  heartRateZones: const [
    ZoneSeconds(zone: 1, seconds: 48 * 60),
    ZoneSeconds(zone: 2, seconds: 22 * 60),
    ZoneSeconds(zone: 3, seconds: 4 * 60),
  ],
  load: TrainingLoad(
    fitness: 64.2,
    fatigue: 60.4,
    form: 3.8,
    acuteChronic: 0.94,
    state: state,
  ),
  history: [
    for (final (i, d) in _dates(7).indexed)
      DayValue(date: d, value: [12.4, 8.1, 17.2, 5.0, 15.8, 10.2, 6.8][i]),
  ],
);

const _need = SleepNeed(
  totalS: 8 * 3600 + 10 * 60,
  baselineS: 7 * 3600 + 50 * 60,
  baselineLearned: true,
  strainS: 6 * 60,
  strain: 12.4,
  debtS: 70 * 60,
  repaymentS: 14 * 60,
  napsS: 0,
);

SleepDay sleepDay() => SleepDay(
  date: '2026-12-18',
  status: SleepStatus.scored,
  score: 88,
  components: const [],
  missing: const [
    SleepMissing(
      part$: SleepMissingPart.restorative,
      reason: ScoreMissingReason.buildingBaseline,
    ),
  ],
  night: SleepNight(
    asleepS: 7 * 3600 + 56 * 60,
    inBedS: 8 * 3600 + 30 * 60,
    deepS: 88 * 60,
    remS: 102 * 60,
    lightS: 286 * 60,
    awakeS: 14 * 60,
    efficiency: 0.94,
    bedAt: DateTime.utc(2026, 12, 18, 4, 2),
    wakeAt: DateTime.utc(2026, 12, 18, 11, 58),
    utcOffsetMin: -300,
  ),
  need: _need,
  tonight: const SleepTonight(need: _need, wake: '06:55', bedBy: '22:45'),
  consistency: [
    for (final d in _dates(7))
      SleepTimes(
        date: d,
        bedAt: DateTime.parse('${d}T04:00:00Z')
            .subtract(const Duration(days: 0)),
        wakeAt: DateTime.parse('${d}T12:00:00Z'),
        utcOffsetMin: -300,
      ),
  ],
  driftMin: 24.4,
  hrvMs: 58,
  restingHr: 46,
);

/// An in-memory pulse-api serving the three day details, or failing with [status].
class FakeScoresTransport implements ApiTransport {
  FakeScoresTransport({this.status = 200});

  final int status;
  final requests = <ApiRequest>[];

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    requests.add(request);
    if (status != 200) {
      return ApiResponse(
        status,
        jsonEncode({'code': 'internal', 'message': ''}),
      );
    }
    final path = request.path;
    final body = switch (path.split('/').last) {
      'recovery' => recoveryDay().toJson(),
      'strain' => strainDay().toJson(),
      'sleep' => sleepDay().toJson(),
      _ => null,
    };
    if (body == null) {
      return ApiResponse(404, jsonEncode({'code': 'not_found', 'message': ''}));
    }
    return ApiResponse(200, jsonEncode(body));
  }
}

Future<GoRouter> pumpScores(
  WidgetTester tester,
  FakeScoresTransport server,
  String location,
) async {
  tester.view
    ..physicalSize = const Size(390, 2400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(
        path: '/',
        builder: (context, state) => const Scaffold(body: Text('Today')),
      ),
      ...scoreRoutes(),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiProvider.overrideWithValue(PulseApi(server)),
        clockProvider.overrideWithValue(() => _now),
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
    test('durations, clock times and signs', () {
      expect(hoursMinutes(7 * 3600 + 56 * 60), '7:56');
      expect(hoursMinutes(14 * 60), '0:14');
      expect(signedHoursMinutes(6 * 60), '+0:06');
      expect(signedHoursMinutes(-20 * 60), '−0:20');
      expect(clockTime(12, 40), '12:40 pm');
      expect(clockTime(0, 5), '12:05 am');
      expect(clockTime(23, 0, compact: true), '11 pm');
      expect(signed(-0.4, decimals: 1), '−0.4');
      expect(signed(4), '+4');
      expect(signed(0.2), '0');
      expect(thousands(6420), '6,420');
      expect(thousands(123), '123');
    });

    test('the strain summary says how far the target is', () {
      const target = StrainTarget(low: 14, high: 18);
      expect(
        strainSummary(6.8, target, steps: true),
        '7.2 more to reach your target.',
      );
      expect(
        strainSummary(15, target, steps: true),
        'You’re in your target range.',
      );
      expect(
        strainSummary(19.5, target, steps: true),
        '1.5 past the top of your target.',
      );
      expect(
        strainSummary(3, null, steps: false),
        'Strain builds through the day from your activities and steps. '
        'No steps today, so this is your activities alone.',
      );
    });
  });

  group('views', () {
    test('recovery: components, series, week and what is missing', () {
      final view = recoveryView(
        recoveryDay(
          missing: const [
            RecoveryMissing(
              input: RecoveryInput.stress,
              reason: ScoreMissingReason.noData,
            ),
          ],
        ),
        _now,
      );
      expect(view.badge, 'Ready to push');
      expect(view.target, 'Strain target today: 14–18');
      expect(
        [for (final c in view.components) c.note],
        [
          '58 ms · 50% weight',
          '50 bpm · 20%',
          '7:56 · 20%',
          'day avg 31 · 10%',
          'no data last night',
        ],
      );
      expect(view.components.first.value, '+0.9 SD');
      expect(view.components[3].value, '−0.4 SD');
      expect(view.components.last.value, '—');
      expect(view.hrv!.value, '58');
      expect(view.hrv!.change, '+6%');
      // The day without a value breaks the line.
      expect(view.hrv!.chart.lines.length, 2);
      expect(
        [for (final l in view.hrv!.chart.labels) l.text],
        ['5 Dec', '11', 'Today'],
      );
      expect(view.restingHr!.change, '−2 bpm');
      expect(view.restingHr!.better, isTrue);
      expect(
        [for (final d in view.week) d.label],
        ['Sat', 'Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri'],
      );
      expect(view.moved, isEmpty);
    });

    test('recovery: the server\'s week note and what moved it', () {
      final view = recoveryView(
        RecoveryDay.fromJson({
          ...recoveryDay().toJson(),
          'history_note': {
            'text': 'Monday’s 38 followed two hard days.',
            'based_on': ['recovery', 'strain'],
          },
          'factors': [
            {
              'kind': 'alcohol',
              'title': 'No alcohol',
              'text': 'Your last 4 drinking nights cut HRV 14%',
              'effect': 'neutral',
              'drinks': 0,
              'based_on': ['hrv', 'check_in'],
            },
            {
              'kind': 'meal',
              'title': 'Last meal 3 h 10 m before bed',
              'text': 'More than 2 h before bed',
              'effect': 'helped',
              'based_on': ['sleep', 'food'],
            },
            {
              'kind': 'training',
              'title': 'Hard session Wednesday',
              'text': 'Strain 17.2, two days ago',
              'effect': 'hurt',
              'based_on': ['strain'],
            },
          ],
        }),
        _now,
      );
      expect(view.weekCaption, 'Monday’s 38 followed two hard days.');
      expect(
        [for (final m in view.moved) (m.kind, m.value, m.unit, m.tone)],
        [
          (MovedKind.alcohol, '0', 'drinks', MovedTone.neutral),
          (MovedKind.meal, '+', 'helped', MovedTone.helped),
          (MovedKind.training, '\u2212', 'still felt', MovedTone.hurt),
        ],
      );
      expect(view.moved.first.note, 'Your last 4 drinking nights cut HRV 14%');
    });

    test('recovery while calibrating has no score and says why', () {
      final view = recoveryView(
        recoveryDay(status: RecoveryStatus.calibrating),
        _now,
      );
      expect(view.score, isNull);
      expect(view.badge, 'Calibrating');
      expect(view.reason, contains('14 nights'));
      expect(view.target, isNull);
    });

    test('strain: activities, steps, zones and load', () {
      final view = strainView(strainDay(), _now);
      expect(view.summary, '7.2 more to reach your target.');
      expect(view.activities.first.title, 'Easy walk');
      expect(view.activities.first.kind, ActivityKind.walk);
      expect(view.activities.first.note, '12:40 pm · 34 min · avg HR 104');
      expect(view.activities.first.id, 'garmin:101');
      expect(view.activities.last.title, 'Steps and daily movement');
      expect(view.activities.last.note, '6,420 steps');
      expect(view.zones, [48, 22, 4, 0, 0]);
      expect(view.load.fitness, '64');
      expect(view.load.form, '+4');
      expect(view.load.state, 'Building');
      for (final (state, label) in [
        (TrainingLoadState.maintaining, 'Maintaining'),
        (TrainingLoadState.detraining, 'Detraining'),
        (TrainingLoadState.overreaching, 'Overreaching'),
        (null, null),
      ]) {
        expect(strainView(strainDay(state: state), _now).load.state, label);
      }
      expect(view.throughDay.labels.first.text, '6 am');
      expect(view.throughDay.labels.last.text, '10 pm');
      expect(strainView(strainDay(steps: null), _now).activities, hasLength(1));
    });

    test('strain and sleep: the server\'s notes', () {
      final strain = strainView(
        StrainDay.fromJson({
          ...strainDay(steps: null).toJson(),
          'target_note': {
            'text': '7.2 more to reach your target of 14–18.',
            'based_on': ['recovery', 'strain'],
          },
        }),
        _now,
      );
      expect(
        strain.summary,
        '7.2 more to reach your target of 14–18. No steps today, so this is your activities alone.',
      );
      final sleep = sleepView(
        SleepDay.fromJson({
          ...sleepDay().toJson(),
          'consistency_note': {
            'text':
                'Your bedtimes stayed within 12 min of your usual this week.',
            'based_on': ['sleep'],
          },
          'overnight_note': {
            'text': 'HRV was 6% above your usual.',
            'based_on': ['hrv'],
          },
        }),
      );
      expect(
        sleep.consistencyCaption,
        'Your bedtimes stayed within 12 min of your usual this week.',
      );
      expect(sleep.overnightCaption, 'HRV was 6% above your usual.');
      expect(sleepView(sleepDay()).consistencyCaption, isNull);
    });

    test('sleep: the night, its stages, tonight and the week', () {
      final view = sleepView(sleepDay());
      expect(view.asleep, '7:56');
      expect(view.lines, [
        'Need 8:10 · 97% met',
        'In bed 11:02 pm – 6:58 am',
        'Efficiency 94%',
      ]);
      expect(
        view.missing,
        'Scored without deep and REM: not enough nights yet.',
      );
      expect(
        [for (final t in view.totals) '${t.label} ${t.duration} ${t.note}'],
        ['Deep 1:28 18%', 'REM 1:42 21%', 'Light 4:46 60%', 'Awake 0:14 null'],
      );
      expect(
        [for (final r in view.needRows) r.value],
        ['7:50', '+0:06', '+0:14', '0:00'],
      );
      expect(view.bedBy, '10:45 pm');
      expect(view.wake, '6:55');
      expect(view.drift, '±24 min');
      expect(view.consistency.nights.first.bed, -1);
      expect(view.consistency.nights.first.wake, 7);
      expect(view.consistency.bedBy, closeTo(-1.25, 1e-9));
      expect(view.overnight.map((s) => s.value), ['46 bpm', '58 ms']);
    });
  });

  group('the screens', () {
    testWidgets('Recovery loads the day', (tester) async {
      final server = FakeScoresTransport();
      await pumpScores(
        tester,
        server,
        ScoreRoutes.on(ScoreRoutes.recovery, '2026-12-17'),
      );
      expect(server.requests.single.path, '/api/v1/days/2026-12-17/recovery');
      expect(find.text('82'), findsOneWidget);
      expect(find.text('Ready to push'), findsOneWidget);
      expect(find.text('+0.9 SD'), findsOneWidget);
    });

    testWidgets('Strain loads today and lists the activities', (tester) async {
      final server = FakeScoresTransport();
      await pumpScores(tester, server, ScoreRoutes.strain);
      expect(server.requests.single.path, '/api/v1/days/2026-12-18/strain');
      expect(find.text('Easy walk'), findsOneWidget);
      expect(find.text('48 min'), findsOneWidget);
      expect(find.text('Load ratio 0.94'), findsOneWidget);
    });

    testWidgets('Sleep loads and goes back to Today', (tester) async {
      final server = FakeScoresTransport();
      final router = await pumpScores(tester, server, ScoreRoutes.sleep);
      expect(find.text('7:56 asleep', findRichText: true), findsOneWidget);
      expect(find.text('Tonight you need'.toUpperCase()), findsOneWidget);
      expect(find.byType(PulseTabBar), findsOneWidget);
      await tester.tap(find.text('Today').first);
      await tester.pumpAndSettle();
      expect(router.state.uri.path, '/');
    });

    testWidgets('a failure says so and tries again', (tester) async {
      final server = FakeScoresTransport(status: 500);
      await pumpScores(tester, server, ScoreRoutes.recovery);
      expect(find.text("Couldn't load your recovery"), findsOneWidget);
      final before = server.requests.length;
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(server.requests.length, greaterThan(before));
    });
  });
}
