// The recovery, strain and sleep cards' invented data, as the screens' views.
import 'dart:ui' show Offset;

import 'package:pulse/api/api.g.dart';
import 'package:pulse/scores/score_data.dart';
import 'package:pulse/scores/score_widgets.dart';

const _week = ['Sat', 'Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri'];

List<DayBar> _bars(List<double> values) => [
  for (final (i, v) in values.indexed) (value: v, label: _week[i]),
];

List<Offset> _daily(List<double> values) => [
  for (final (i, v) in values.indexed) Offset(i / (values.length - 1), v),
];

/// The recovery card: 82, green, HRV above baseline.
final sampleRecovery = RecoveryView(
  level: RecoveryLevel.green,
  score: 82,
  badge: 'Ready to push',
  reason: 'HRV above baseline and a full night put you in the green.',
  target: 'Strain target today: 14–18',
  baselineNote: 'vs your 60-day baseline',
  components: const [
    ComponentView(name: 'HRV', note: '58 ms · 50% weight', z: 0.9),
    ComponentView(name: 'Resting HR', note: '50 bpm · 20%', z: 0.6),
    ComponentView(name: 'Sleep', note: '7:56 · 20%', z: 0.2),
    ComponentView(name: 'Stress', note: 'day avg 31 · 10%', z: -0.4),
  ],
  hrv: SeriesView(
    value: '58',
    caption: 'ms overnight average · band = your normal range',
    change: '+6%',
    chart: LineChartView(
      min: 40,
      max: 64,
      ticks: const [
        (value: 44, label: '44'),
        (value: 52, label: '52'),
        (value: 60, label: '60'),
      ],
      labels: const [
        (at: 0, text: '5 Dec', align: 0),
        (at: 6 / 13, text: '11', align: 0.5),
        (at: 1, text: 'Today', align: 1),
      ],
      lines: [
        _daily([49, 52, 47, 44, 50, 53, 55, 51, 46, 48, 53, 56, 55, 58]),
      ],
      bandLow: 47,
      bandHigh: 56,
    ),
  ),
  restingHr: SeriesView(
    change: '−2 bpm',
    chart: LineChartView(
      min: 46,
      max: 58,
      ticks: const [
        (value: 48, label: '48'),
        (value: 52, label: '52'),
        (value: 56, label: '56'),
      ],
      labels: const [
        (at: 0, text: '5 Dec', align: 0),
        (at: 1, text: 'Today', align: 1),
      ],
      lines: [
        _daily([52, 51, 53, 55, 52, 51, 50, 51, 54, 53, 51, 50, 51, 50]),
      ],
      bandLow: 50,
      bandHigh: 53,
    ),
  ),
  week: _bars([71, 64, 38, 55, 69, 74, 82]),
  weekCaption: 'Monday’s 38 followed two hard days and 5 h 50 m of sleep.',
  moved: const [
    MovedView(
      kind: MovedKind.alcohol,
      title: 'No alcohol',
      note: 'Your last 4 drinking nights cut HRV 14%',
      value: '0',
      unit: 'drinks',
    ),
    MovedView(
      kind: MovedKind.meal,
      title: 'Dinner at 7:10 pm',
      note: 'More than 3 h before bed',
      value: '+',
      unit: 'helped',
      tone: MovedTone.helped,
    ),
    MovedView(
      kind: MovedKind.training,
      title: 'Hard session Wednesday',
      note: 'Strain 17.2, two nights ago',
      value: '−',
      unit: 'still felt',
      tone: MovedTone.hurt,
    ),
  ],
);

double _hour(double h) => (h - 6) / 16;

/// The strain card: 6.8 mid-afternoon, below its 14–18 target, with an evening session planned.
final sampleStrain = StrainView(
  strain: 6.8,
  target: StrainTarget(low: 14, high: 18),
  summary: '7.2 more to reach your target. Tonight’s intervals should get you to about 15.',
  planned: true,
  throughDay: LineChartView(
    min: 0,
    max: 21,
    ticks: const [
      (value: 0, label: '0'),
      (value: 7, label: '7'),
      (value: 14, label: '14'),
      (value: 21, label: '21'),
    ],
    labels: [
      (at: 0, text: '6 am', align: 0),
      (at: _hour(12), text: '12 pm', align: 0.5),
      (at: _hour(18), text: '6 pm', align: 0.5),
      (at: 1, text: '10 pm', align: 1),
    ],
    lines: [
      [
        for (final (i, v) in [
          0.0,
          0,
          0.2,
          0.4,
          0.6,
          1.0,
          1.4,
          2.3,
          3.6,
          5.9,
          6.4,
          6.8,
        ].indexed)
          Offset(_hour(6.0 + i), v.toDouble()),
      ],
    ],
    dashed: [
      Offset(_hour(17), 6.8),
      Offset(_hour(18), 6.8),
      Offset(_hour(20), 15),
      Offset(_hour(22), 15.2),
    ],
    bandLow: 14,
    bandHigh: 18,
  ),
  activities: const [
    ActivityView(
      kind: ActivityKind.walk,
      title: 'Easy walk',
      note: '12:40 pm · 34 min · avg HR 104',
      strain: '3.1',
      id: 'garmin:1',
    ),
    ActivityView(
      kind: ActivityKind.steps,
      title: 'Steps and daily movement',
      note: '6,420 steps',
      strain: '2.4',
    ),
    ActivityView(
      kind: ActivityKind.stress,
      title: 'Day stress',
      note: 'avg 31 · low',
      strain: '1.3',
    ),
  ],
  zones: const [48, 22, 4, 0, 0],
  load: const LoadView(
    fitness: '64',
    fatigue: '60',
    form: '+4',
    formPositive: true,
    state: 'Building',
    ratio: 0.94,
  ),
  week: _bars([12.4, 8.1, 17.2, 5.0, 15.8, 10.2, 6.8]),
);

/// The hypnogram's stretches in the card's points along its 48–326 axis.
List<StageSpan> _spans(List<(double, double, StageKind)> rects) => [
  for (final (x, w, stage) in rects)
    (stage: stage, start: (x - 48) / 278, end: (x + w - 48) / 278),
];

/// A consistency chart x as an hour from midnight, on its 36–326 axis from 9 pm to 8 am.
double _h(double x) => (x - 36) / 290 * 11 - 3;

/// The sleep card: 88 after 7:56 asleep.
final sampleSleep = SleepView(
  score: 88,
  asleep: '7:56',
  lines: const [
    'Need 8:10 · 96% met',
    'In bed 11:02 pm – 6:58 am',
    'Efficiency 94%',
  ],
  stages: _spans(const [
    (48.0, 3.5, StageKind.awake),
    (51.5, 22.9, StageKind.light),
    (74.4, 28.2, StageKind.deep),
    (102.5, 24.6, StageKind.light),
    (127.2, 19.4, StageKind.rem),
    (146.5, 33.4, StageKind.light),
    (180.0, 17.6, StageKind.deep),
    (197.6, 30.8, StageKind.light),
    (228.3, 23.8, StageKind.rem),
    (252.1, 3.5, StageKind.awake),
    (255.6, 29.9, StageKind.light),
    (285.5, 26.4, StageKind.rem),
    (311.9, 14.1, StageKind.light),
  ]),
  stageLabels: const [
    (at: 0, text: '11 pm', align: 0),
    (at: (151.8 - 48) / 278, text: '1 am', align: 0.5),
    (at: (257.4 - 48) / 278, text: '3 am', align: 0.5),
    (at: 1, text: '7 am', align: 1),
  ],
  totals: const [
    StageTotal(StageKind.deep, 'Deep', '1:28', '19% · normal'),
    StageTotal(StageKind.rem, 'REM', '1:42', '21% · normal'),
    StageTotal(StageKind.light, 'Light', '4:46', '60%'),
    StageTotal(StageKind.awake, 'Awake', '0:14', '2 wakes'),
  ],
  tonight: '8:10',
  needRows: const [
    NeedRow('Baseline need', 'learned from rest days', '7:50'),
    NeedRow('Yesterday’s strain', 'strain 12.4', '+0:06'),
    NeedRow('Sleep debt', '1:10 owed this week', '+0:14'),
    NeedRow('Naps', null, '0:00'),
  ],
  bedBy: '10:45 pm',
  wake: '6:55',
  consistency: ConsistencyView(
    start: -3,
    end: 8,
    nights: [
      for (final (i, (bed, wake)) in const [
        (101.9, 299.6),
        (82.1, 282.0),
        (117.3, 271.1),
        (88.7, 286.4),
        (84.3, 284.2),
        (93.1, 290.8),
        (89.6, 298.8),
      ].indexed)
        (label: _week[i], bed: _h(bed), wake: _h(wake)),
    ],
    labels: const [(-2, '10 pm'), (0, '12 am'), (4, '4 am'), (7, '7 am')],
    bedBy: _h(82.1),
  ),
  drift: '±24 min',
  consistencyCaption: 'Monday’s 12:05 am bedtime cost 41 minutes and that morning’s Recovery fell to 38.',
  overnight: const [
    (value: '46 bpm', label: 'Lowest HR, 3:12 am'),
    (value: '58 ms', label: 'HRV average'),
    (value: '14.2', label: 'Breaths / min'),
  ],
  overnightCaption: 'Lowest heart rate in the first half of the night: a sign the evening meal and training were early enough.',
);
