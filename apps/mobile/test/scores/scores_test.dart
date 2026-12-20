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
  stepsStrain: steps == null ? null : 2.4,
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
    stages: [
      for (final (stage, from, to) in const [
        (SleepSpanStage.awake, (4, 2), (4, 8)),
        (SleepSpanStage.light, (4, 8), (5, 0)),
        (SleepSpanStage.deep, (5, 0), (6, 0)),
        (SleepSpanStage.rem, (6, 0), (6, 40)),
        (SleepSpanStage.asleep, (6, 40), (8, 0)),
        (SleepSpanStage.awake, (8, 0), (8, 5)),
        (SleepSpanStage.deep, (8, 5), (8, 33)),
        (SleepSpanStage.rem, (8, 33), (9, 35)),
        (SleepSpanStage.light, (9, 35), (11, 58)),
      ])
        SleepSpan(
          stage: stage,
          start: DateTime.utc(2026, 12, 18, from.$1, from.$2),
          end: DateTime.utc(2026, 12, 18, to.$1, to.$2),
        ),
    ],
    awakeCount: 2,
    deepUsual: StageUsual.normal,
    remUsual: StageUsual.high,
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
  restingHr: 48,
  lowestHr: 46,
  lowestHrAt: DateTime.utc(2026, 12, 18, 8, 12),
  breathingRate: 14.2,
);

List<RangeValue> _points(List<double?> values, ScoreRange range) {
  final step = range == ScoreRange.sixMonths ? 7 : 1;
  final last = DateTime(2026, 12, 18);
  final n = values.length;
  return [
    for (final (i, v) in values.indexed)
      RangeValue(
        from: _iso(
          last.subtract(Duration(days: (n - 1 - i) * step + step - 1)),
        ),
        to: _iso(last.subtract(Duration(days: (n - 1 - i) * step))),
        value: v,
      ),
  ];
}

int _count(ScoreRange range) => switch (range) {
  ScoreRange.week => 7,
  ScoreRange.month => 30,
  ScoreRange.sixMonths => 26,
};

RecoveryRange recoveryRange([ScoreRange range = ScoreRange.week]) {
  final n = _count(range);
  return RecoveryRange(
    date: '2026-12-18',
    range: range,
    from: '2026-12-12',
    to: '2026-12-18',
    scored: 7,
    score: 65,
    level: RecoveryLevel.yellow,
    levels: const LevelCounts(green: 4, yellow: 2, red: 1),
    components: const [
      RecoveryComponent(
        input: RecoveryInput.hrv,
        z: 0.3,
        weight: 0.5,
        value: 55.4,
      ),
      RecoveryComponent(
        input: RecoveryInput.restingHr,
        z: -0.2,
        weight: 0.2,
        value: 51,
      ),
    ],
    hrv: RangeSeries(
      points: _points([for (var i = 0; i < n; i++) 50.0 + i % 5], range),
      mean: 52.6,
      low: 47,
      high: 56,
      baseline: 50,
    ),
    restingHr: RangeSeries(
      points: _points([for (var i = 0; i < n; i++) 52.0 - i % 3], range),
      mean: 51.2,
      low: 50,
      high: 53,
      baseline: 52,
    ),
    history: _points([
      for (var i = 0; i < n; i++) i == 0 ? null : 60.0 + i % 20,
    ], range),
  );
}

StrainRange strainRange([ScoreRange range = ScoreRange.week]) => StrainRange(
  date: '2026-12-18',
  range: range,
  from: '2026-12-12',
  to: '2026-12-18',
  strain: 9.43,
  tss: 640,
  steps: 7210,
  missing: const [],
  activities: const [
    ActivityTotal(
      sport: ActivityTotalSport.run,
      typeKey: 'trail_running',
      count: 3,
      durationS: 3 * 3600 + 600,
      distanceM: 31400,
      tss: 260,
      strain: 11.24,
    ),
    ActivityTotal(
      sport: ActivityTotalSport.other,
      typeKey: 'walking',
      count: 1,
      durationS: 1800,
      tss: 20,
      strain: 3.1,
    ),
  ],
  heartRateZones: const [
    ZoneSeconds(zone: 1, seconds: 9000),
    ZoneSeconds(zone: 2, seconds: 3000),
    ZoneSeconds(zone: 3, seconds: 600),
  ],
  load: const TrainingLoad(
    fitness: 64,
    fatigue: 60,
    form: 4,
    acuteChronic: 0.94,
    state: TrainingLoadState.building,
  ),
  history: _points([
    for (var i = 0; i < _count(range); i++) 5.0 + i % 9,
  ], range),
);

SleepRange sleepRange([ScoreRange range = ScoreRange.week]) {
  final n = _count(range);
  final points = _points(List.filled(n, null), range);
  return SleepRange(
    date: '2026-12-18',
    range: range,
    from: points.first.from,
    to: '2026-12-18',
    nights: 6,
    scored: 6,
    score: 81,
    asleepS: 7 * 3600 + 32 * 60,
    needS: 8 * 3600 + 5 * 60,
    inBedS: 8 * 3600,
    efficiency: 0.92,
    deepS: 5100,
    remS: 6000,
    lightS: 15000,
    awakeS: 900,
    bed: '23:10',
    wake: '06:55',
    consistency: [
      for (final (i, p) in points.indexed)
        RangeTimes(
          from: p.from,
          to: p.to,
          bed: i == 0 ? null : '23:${(i % 6).toString().padLeft(2, '0')}',
          wake: i == 0 ? null : '06:5${i % 10}',
        ),
    ],
    driftMin: 17.6,
    hrvMs: 57.4,
    restingHr: 47.2,
  );
}

/// An in-memory pulse-api serving the three day details and their ranges, or failing with [status].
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
    final segments = path.split('/');
    if (segments.last == 'range') {
      final range = ScoreRange.fromJson(request.query['range']);
      final body = switch (segments[segments.length - 2]) {
        'recovery' => recoveryRange(range).toJson(),
        'strain' => strainRange(range).toJson(),
        'sleep' => sleepRange(range).toJson(),
        _ => null,
      };
      return ApiResponse(200, jsonEncode(body));
    }
    final body = switch (segments.last) {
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
      expect(view.activities.last.strain, '2.4');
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
      expect(view.throughDay!.labels.first.text, '6 am');
      expect(view.throughDay!.labels.last.text, '10 pm');
      expect(strainView(strainDay(steps: null), _now).activities, hasLength(1));
      // A day from a server that didn't send the steps' share: the row shows no number.
      final older = StrainDay.fromJson(
        strainDay().toJson()..remove('steps_strain'),
      );
      expect(strainView(older, _now).activities.last.strain, isNull);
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
        [
          'Deep 1:28 18% · normal',
          'REM 1:42 21% · high',
          'Light 4:46 60%',
          'Awake 0:14 2 wakes',
        ],
      );
      expect(view.stages, hasLength(9));
      expect(view.stages.first, (
        stage: StageKind.awake,
        start: 0.0,
        end: 6 / 476,
      ));
      expect(view.stages[4].stage, StageKind.light, reason: 'unstaged sleep');
      expect(view.stages.last.end, 1.0);
      expect(
        [for (final l in view.stageLabels) (l.text, l.align)],
        [
          ('11 pm', 0.0),
          ('1 am', 0.5),
          ('3 am', 0.5),
          ('5 am', 0.5),
          ('7 am', 1.0),
        ],
      );
      expect(view.stageLabels[1].at, closeTo(118 / 476, 1e-9));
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
      expect(view.overnight, [
        (value: '46 bpm', label: 'Lowest HR, 3:12 am'),
        (value: '58 ms', label: 'HRV average'),
        (value: '14.2', label: 'Breaths / min'),
      ]);
    });

    test(
      'sleep: without a timeline, wakes, usual shares or Garmin\'s overnight',
      () {
        final view = sleepView(
          SleepDay.fromJson({
            ...sleepDay().toJson(),
            'night': {
              ...sleepDay().night!.toJson(),
              'stages': null,
              'awake_count': null,
              'deep_usual': null,
              'rem_usual': null,
            },
            'lowest_hr': null,
            'lowest_hr_at': null,
            'breathing_rate': null,
          }),
        );
        expect(view.stages, isEmpty);
        expect(view.stageLabels, isEmpty);
        expect(
          [for (final t in view.totals) t.note],
          ['18%', '21%', '60%', null],
        );
        expect(view.overnight, [
          (value: '48 bpm', label: 'Resting HR'),
          (value: '58 ms', label: 'HRV average'),
        ]);
      },
    );

    test('ranges: labels for a week, a month and 6 months', () {
      final week = _points(List.filled(7, null), ScoreRange.week);
      expect(rangeLabels([for (final p in week) p.to], ScoreRange.week), [
        'Sat',
        'Sun',
        'Mon',
        'Tue',
        'Wed',
        'Thu',
        'Fri',
      ]);
      final month = rangeLabels([
        for (final p in _points(List.filled(30, null), ScoreRange.month)) p.to,
      ], ScoreRange.month);
      expect(month.last, '18');
      expect(month[22], '11');
      expect(month.where((l) => l.isNotEmpty), ['20', '27', '4', '11', '18']);
      final six = rangeLabels([
        for (final p in _points(List.filled(26, null), ScoreRange.sixMonths))
          p.to,
      ], ScoreRange.sixMonths);
      expect(six, hasLength(26));
      expect(six.where((l) => l.isNotEmpty), [
        'Jul',
        'Aug',
        'Sep',
        'Oct',
        'Nov',
        'Dec',
      ]);
    });

    test('recovery over a range: the mean, its levels and the points', () {
      final view = recoveryRangeView(recoveryRange(), _now);
      expect(view.score, 65);
      expect(view.level, RecoveryLevel.yellow);
      expect(view.badge, '7-day average');
      expect(
        view.reason,
        '4 green, 2 yellow and 1 red mornings in these 7 days.',
      );
      expect(view.target, isNull);
      expect(view.componentsTitle, 'What made these scores');
      expect(view.baselineNote, 'mean of the mornings');
      expect(view.components.first.note, '55 ms · 50% weight');
      expect(view.components.first.value, '+0.3 SD');
      expect(view.hrvTitle, 'HRV · 7 days');
      expect(view.hrv!.value, '53');
      expect(view.hrv!.change, '+5%');
      expect(view.restingHr!.change, '−1 bpm');
      expect(view.restingHr!.better, isTrue);
      expect(view.weekTitle, 'Last 7 days');
      expect(view.week, hasLength(7));
      expect(view.week.first.value, isNull);
      expect(view.moved, isEmpty);
      expect(view.weekCaption, isNull);
      final six = recoveryRangeView(recoveryRange(ScoreRange.sixMonths), _now);
      expect(six.badge, '6-month average');
      expect(six.weekTitle, 'Last 26 weeks');
      expect(six.week, hasLength(26));
      expect(six.hrv!.chart.labels.map((l) => l.text), ['26 Jun', 'Today']);
      expect(
        levelWords(const LevelCounts(green: 1, yellow: 0, red: 0)),
        '1 green morning',
      );
    });

    test('strain over a range: the mean day and the activities by type', () {
      final view = strainRangeView(strainRange(ScoreRange.month));
      expect(view.strain, 9.43);
      expect(view.target, isNull);
      expect(view.throughDay, isNull);
      expect(
        view.summary,
        'Your average day over these 30 days, from 4 activities and 7,210 steps a day.',
      );
      final run = view.activities.first;
      expect(run.title, 'Trail running');
      expect(run.kind, ActivityKind.run);
      expect(run.note, '3 h 10 min · 31.4 km · avg strain 11.2');
      expect((run.strain, run.unit), ('3', 'sessions'));
      expect(view.activities[1].kind, ActivityKind.walk);
      expect(view.activities[1].unit, 'session');
      expect(view.activities.last.note, '7,210 steps a day');
      expect(view.zones, [150, 50, 10, 0, 0]);
      expect(view.zoneLabels, ['3 h', '50 min', '10 min', '0 min', '0 min']);
      expect(view.zonesTitle, 'Heart-rate zones · 30 days');
      expect(view.weekTitle, 'Last 30 days');
      expect(view.week, hasLength(30));
      expect(view.load.state, 'Building');
      final none = strainRangeView(
        StrainRange.fromJson({
          ...strainRange().toJson(),
          'activities': <Object>[],
          'steps': null,
        }),
      );
      expect(
        none.summary,
        'Your average day over these 7 days. No steps, so this is your activities alone.',
      );
    });

    test('sleep over a range: the mean night and each point\'s times', () {
      final view = sleepRangeView(sleepRange());
      expect(view.score, 81);
      expect(view.asleep, '7:32');
      expect(view.lines, [
        'Need 8:05 · 93% met',
        'Usually in bed 11:10 pm – 6:55 am',
        'Efficiency 92%',
      ]);
      expect(view.stagesTitle, 'Average night');
      expect(
        [for (final t in view.totals) '${t.label} ${t.duration} ${t.note}'],
        ['Deep 1:25 19%', 'REM 1:40 22%', 'Light 4:10 55%', 'Awake 0:15 null'],
      );
      expect(view.tonight, isNull);
      expect(view.needRows, isEmpty);
      expect(view.drift, '±18 min');
      expect(view.consistency.nights, hasLength(7));
      expect(view.consistency.nights.first.bed, isNull);
      expect(view.consistency.nights[1].bed, closeTo(-1 + 1 / 60, 1e-9));
      expect(view.consistency.nights[1].wake, closeTo(6 + 51 / 60, 1e-9));
      expect(view.consistency.bedBy, isNull);
      expect(view.overnight.map((s) => s.value), ['47 bpm', '57 ms']);
      final empty = sleepRangeView(
        SleepRange.fromJson({
          'date': '2026-12-18',
          'range': 'month',
          'from': '2026-11-19',
          'to': '2026-12-18',
          'nights': 0,
          'scored': 0,
          'consistency': <Object>[],
        }),
      );
      expect(empty.asleep, isNull);
      expect(empty.lines, ['No nights recorded in these 30 days.']);
      expect(empty.consistency.nights, isEmpty);
      expect(empty.totals, isEmpty);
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

    testWidgets('Recovery switches to a range and back', (tester) async {
      final server = FakeScoresTransport();
      await pumpScores(tester, server, ScoreRoutes.recovery);
      await tester.tap(find.text('Week'));
      await tester.pumpAndSettle();
      final request = server.requests.last;
      expect(request.path, '/api/v1/days/2026-12-18/recovery/range');
      expect(request.query['range'], 'week');
      expect(find.text('7-day average'), findsOneWidget);
      expect(find.text('HRV · 7 days'.toUpperCase()), findsOneWidget);
      expect(find.text('Things that moved it'), findsNothing);
      await tester.tap(find.text('6M'));
      await tester.pumpAndSettle();
      expect(server.requests.last.query['range'], 'six_months');
      expect(find.text('Last 26 weeks'.toUpperCase()), findsOneWidget);
      await tester.tap(find.text('Day'));
      await tester.pumpAndSettle();
      expect(find.text('Ready to push'), findsOneWidget);
    });

    testWidgets('Strain over a month lists the activities by type', (
      tester,
    ) async {
      final server = FakeScoresTransport();
      await pumpScores(tester, server, ScoreRoutes.strain);
      await tester.tap(find.text('Month'));
      await tester.pumpAndSettle();
      expect(server.requests.last.query['range'], 'month');
      expect(find.text('Trail running'), findsOneWidget);
      expect(find.text('sessions'), findsOneWidget);
      expect(find.text('3 h'), findsOneWidget);
      expect(find.text('Through the day'.toUpperCase()), findsNothing);
      expect(find.text('Last 30 days'.toUpperCase()), findsOneWidget);
    });

    testWidgets('Sleep over a range has no tonight', (tester) async {
      final server = FakeScoresTransport();
      await pumpScores(tester, server, ScoreRoutes.sleep);
      await tester.tap(find.text('Week'));
      await tester.pumpAndSettle();
      expect(server.requests.last.path, '/api/v1/days/2026-12-18/sleep/range');
      expect(find.text('7:32 asleep', findRichText: true), findsOneWidget);
      expect(find.text('Average night'.toUpperCase()), findsOneWidget);
      expect(find.text('Tonight you need'.toUpperCase()), findsNothing);
      expect(find.text('±18 min'), findsOneWidget);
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
