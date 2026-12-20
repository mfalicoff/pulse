// The strength-detail, walk-detail, swim-detail and other-detail cards' invented data, as the workout screen's view,
// and the map placeholder the cards draw the route over.
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';
import 'package:pulse/workouts/workout_view.dart';

/// The cards' smooth invented series: a base with a few waves.
List<double> series(
  int n,
  double base,
  double amp,
  double f1,
  double f2,
  double drift,
) => [
  for (var i = 0; i < n; i++)
    base +
        amp * math.sin(i * f1) +
        amp * 0.5 * math.sin(i * f2 + 1) +
        drift * i / n,
];

List<List<Offset>> _line(List<double> values) => [
  [for (final (i, v) in values.indexed) Offset(i / (values.length - 1), v)],
];

const _hrRanges = [
  '< 146 bpm · recovery',
  '146–154 · aerobic',
  '155–162 · tempo',
  '163–171 · threshold',
  '172+ · VO2max',
];
const _swimRanges = [
  'slower than 2:12',
  '2:00–2:12',
  '1:54–1:59',
  '1:49–1:53',
  'faster than 1:49',
];

String _clock(int sec) {
  final h = sec ~/ 3600;
  final m = sec % 3600 ~/ 60;
  final x = (sec % 60).toString().padLeft(2, '0');
  return h > 0 ? '$h:${m.toString().padLeft(2, '0')}:$x' : '$m:$x';
}

List<ZoneRowView> _zones(List<int> times, List<String> ranges) {
  final total = times.reduce((a, b) => a + b);
  return [
    for (final (i, sec) in times.indexed)
      ZoneRowView(
        number: i + 1,
        range: ranges[i],
        time: _clock(sec),
        percent: (sec / total * 100).round(),
      ),
  ];
}

ChartBlock _heartRate(
  List<double> values,
  double min,
  double max,
  List<double> ticks,
  String end,
  String note,
) => ChartBlock(
  title: 'Heart rate',
  note: note,
  chart: ChartView(
    min: min,
    max: max,
    ticks: [for (final t in ticks) (value: t, label: '${t.round()}')],
    start: '0:00',
    end: end,
    lines: _line(values),
  ),
);

const _threshold = 'threshold 171 bpm ›';

Tone _band(int v) => v >= 67
    ? Tone.high
    : v >= 34
    ? Tone.mid
    : Tone.low;

// --- Strength ------------------------------------------------------------------------------------------------------

/// The strength card in [mode]: `default` (from the template), `imported` or `unlinked`.
WorkoutView sampleStrength(String mode) {
  final unlinked = mode == 'unlinked';
  final imported = mode == 'imported';
  const ex = [
    ('Weighted pull-up', '4 × 6', '+20 kg · 6, 6, 5, 5 · RIR 1–2', '4 sets'),
    ('Chest-supported row', '4 × 10', '32 kg · 10, 10, 9, 8 · RIR 2', '4 sets'),
    ('Face pull', '3 × 15', '18 kg · 15, 15, 14 · RIR 2', '3 sets'),
    ('Incline curl', '3 × 12', '12 kg · 12, 11, 10 · RIR 1', '3 sets'),
  ];
  const m = [
    ('Lats', 56, '7.6'),
    ('Upper back', 61, '8.1'),
    ('Biceps', 58, '5.4'),
    ('Rear delts', 72, '3.0'),
    ('Forearms', 81, '2.2'),
  ];
  final hr = [
    for (final (i, v) in series(40, 114, 11, 0.55, 1.3, 8).indexed)
      i < 3 ? 90.0 + i * 8 : v,
  ];
  return WorkoutView(
    title: unlinked ? 'Strength training' : 'Pull B',
    sources: 'Garmin · MacroFactor Workouts',
    meta: 'Friday 18 Dec · 6:10–7:02 pm',
    stats: [
      const StatTile('52:04', 'duration'),
      const StatTile('118', 'avg bpm'),
      const StatTile('310', 'kcal'),
      StatTile(unlinked ? '—' : '14', 'hard sets'),
      StatTile(imported ? '6,940' : '—', 'kg volume'),
      StatTile(unlinked ? '3.1' : '5.2', 'strain', strain: true),
    ],
    strength: StrengthView(
      sessionId: 'garmin:1001',
      routine: unlinked ? null : 'Pull B',
      linkNote: imported
          ? 'Sets from your Workout Log import'
          : 'Linked by the session title',
      pickNote:
          'MacroFactor Workouts sent the session without its sets. Pick the routine so its sets count toward '
          'muscle readiness.',
      imported: imported,
      exercises: [
        for (final (name, tpl, real, n) in ex)
          ExerciseSetsView(
            name,
            imported ? real : 'Template · RIR assumed 2',
            imported ? n : tpl,
          ),
      ],
      setsNote: imported
          ? 'Real sets replace the template, so muscle load and strength trends are exact.'
          : '52 min against your usual 55 min, so sets count at 95%. Import your Workout Log to make them exact.',
      muscles: [
        for (final (name, mid, sets) in m)
          MuscleLoadView(
            name: name,
            readiness: mid,
            tone: _band(mid),
            sets: sets,
            low: imported ? null : math.max(0, mid - 9),
            high: imported ? null : math.max(0, mid - 9) + 18,
          ),
      ],
      musclesNote: imported
          ? 'Hard sets weighted by how much each exercise works the muscle.'
          : 'Shaded range: set counts come from the template, not what you lifted.',
    ),
    blocks: [
      _heartRate(hr, 80, 160, [100, 140], '52:04', 'avg 118 · max 152 bpm'),
      ZonesBlock(
        title: 'Heart rate zones',
        link: _threshold,
        rows: _zones([1320, 1150, 520, 134, 0], _hrRanges),
      ),
    ],
    load: WorkoutLoadView(
      tss: unlinked ? '24' : '41',
      strain: unlinked ? '3.1' : '5.2',
      note: unlinked
          ? 'From heart rate only until a routine is picked.'
          : imported
          ? "From your real hard sets and the session's length."
          : "From the template's hard sets and the session's length.",
    ),
  );
}

// --- The map -------------------------------------------------------------------------------------------------------

/// An SVG path of `M`, `C` and `S` commands, sampled every point, as the route map's 0–1 coordinates.
RouteMapView routeFromSvg(String d) {
  final tokens = RegExp(r'[MCS]|-?\d+(?:\.\d+)?')
      .allMatches(d)
      .map((m) => m.group(0)!)
      .toList();
  final path = ui.Path();
  var i = 0;
  var command = '';
  Offset current = Offset.zero;
  Offset? control;
  double next() => double.parse(tokens[i++]);
  while (i < tokens.length) {
    if (RegExp('[MCS]').hasMatch(tokens[i])) command = tokens[i++];
    switch (command) {
      case 'M':
        current = Offset(next(), next());
        path.moveTo(current.dx, current.dy);
      case 'C':
        final c1 = Offset(next(), next());
        final c2 = Offset(next(), next());
        final end = Offset(next(), next());
        path.cubicTo(c1.dx, c1.dy, c2.dx, c2.dy, end.dx, end.dy);
        control = c2;
        current = end;
      case 'S':
        final c1 = control == null ? current : current * 2 - control;
        final c2 = Offset(next(), next());
        final end = Offset(next(), next());
        path.cubicTo(c1.dx, c1.dy, c2.dx, c2.dy, end.dx, end.dy);
        control = c2;
        current = end;
    }
  }
  final points = <Offset>[];
  for (final metric in path.computeMetrics()) {
    for (var t = 0.0; t <= metric.length; t += 1) {
      points.add(metric.getTangentForOffset(t)!.position);
    }
    points.add(metric.getTangentForOffset(metric.length)!.position);
  }
  return RouteMapView([for (final p in points) Offset(p.dx / 358, p.dy / 220)]);
}

/// The cards' map placeholder: a dark ground, a few streets and a park with its name. Map tiles may differ from it.
class CardMapBackdrop extends StatelessWidget {
  const CardMapBackdrop(this.label, {super.key});

  final String label;

  @override
  Widget build(BuildContext context) =>
      CustomPaint(painter: _BackdropPainter(label));
}

class _BackdropPainter extends CustomPainter {
  _BackdropPainter(this.label);

  final String label;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 358, size.height / 220);
    canvas.drawRect(
      const Rect.fromLTWH(0, 0, 358, 220),
      Paint()..color = const Color(0xFF111513),
    );
    final street = Paint()..color = const Color(0xFF1D2320);
    for (final (a, b, w) in const [
      (Offset(20, 0), Offset(60, 220), 3.0),
      (Offset(130, 0), Offset(170, 220), 2.0),
      (Offset(250, 0), Offset(290, 220), 2.0),
      (Offset(0, 60), Offset(358, 30), 2.0),
      (Offset(0, 160), Offset(358, 130), 3.0),
    ]) {
      canvas.drawLine(a, b, street..strokeWidth = w);
    }
    canvas.drawOval(
      Rect.fromCenter(center: const Offset(210, 96), width: 192, height: 104),
      Paint()..color = const Color(0xFF14201A),
    );
    final painter = TextPainter(
      text: TextSpan(
        text: label,
        style: const TextStyle(
          fontFamily: 'Inter',
          fontSize: 10,
          color: Color(0xFF7D8A82),
        ),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    final baseline = painter.computeDistanceToActualBaseline(
      TextBaseline.alphabetic,
    );
    painter
      ..paint(canvas, Offset(236 - painter.width / 2, 84 - baseline))
      ..dispose();
  }

  @override
  bool shouldRepaint(_BackdropPainter old) => old.label != label;
}

// --- Walk ----------------------------------------------------------------------------------------------------------

/// The walk card: a hike with GPS, or with [gps] false a walk without.
WorkoutView sampleWalk({required bool gps}) {
  final hr = gps
      ? [
          for (final (i, v) in series(42, 112, 9, 0.35, 0.9, 6).indexed)
            v + (i > 6 && i < 20 ? 14 : 0),
        ]
      : series(30, 98, 6, 0.4, 1.1, 4);
  const elevation = <double>[
    212, 260, 330, 410, 480, 560, 640, 700, 760, 820, 852, //
    830, 780, 700, 610, 520, 430, 340, 270, 220, 212,
  ];
  const splits = [
    ('0–2', '15:40', '+182', '118', 86),
    ('2–4', '17:05', '+236', '126', 94),
    ('4–6', '16:20', '+196', '124', 90),
    ('6–8', '12:10', '−214', '104', 67),
    ('8–10', '11:30', '−238', '101', 63),
    ('10–12.4', '11:50', '−188', '98', 65),
  ];
  final muscles = gps
      ? const [('Quads', 58), ('Calves', 64), ('Glutes', 71)]
      : const [('Calves', 88), ('Quads', 92)];
  return WorkoutView(
    title: gps ? 'Hike' : 'Walk',
    sources: gps ? 'Garmin' : 'Health Connect',
    meta: gps
        ? 'Sunday 13 Dec · 9:12 am · 4 °C, clear'
        : 'Thursday 17 Dec · 12:35 pm',
    map: gps
        ? routeFromSvg(
            'M60 186 C 90 170, 100 140, 130 128 S 180 120, 196 92 S 230 48, 270 56 S 318 92, 300 120 '
            'S 240 150, 214 160 S 150 176, 120 182 S 76 192, 60 186',
          )
        : null,
    stats: gps
        ? const [
            StatTile('12.4', 'km'),
            StatTile('3:42', 'hours'),
            StatTile('+640', 'm ascent'),
            StatTile('14:21', 'avg /km'),
            StatTile('112', 'avg bpm'),
            StatTile('8.9', 'strain', strain: true),
          ]
        : const [
            StatTile('3.1', 'km'),
            StatTile('38:10', 'duration'),
            StatTile('4,180', 'steps'),
            StatTile('12:19', 'avg /km'),
            StatTile('98', 'avg bpm'),
            StatTile('1.4', 'strain', strain: true),
          ],
    blocks: [
      if (gps)
        ChartBlock(
          title: 'Elevation',
          note: '+640 m · −640 m',
          chart: ChartView(
            min: 150,
            max: 900,
            ticks: const [
              (value: 300, label: '300 m'),
              (value: 700, label: '700 m'),
            ],
            start: '0 km',
            end: '12.4 km',
            lines: _line(elevation),
            height: 100,
            area: true,
            strain: false,
          ),
        ),
      _heartRate(
        hr,
        80,
        160,
        [100, 140],
        gps ? '3:42:10' : '38:10',
        gps ? 'avg 112 · max 151 bpm' : 'avg 98 · max 112 bpm',
      ),
      ZonesBlock(
        title: 'Heart rate zones',
        link: _threshold,
        rows: _zones(
          gps ? [7400, 4300, 1300, 330, 0] : [2290, 0, 0, 0, 0],
          _hrRanges,
        ),
      ),
    ],
    splits: gps
        ? SplitsView(
            note: 'per 2 km',
            rows: [
              for (final (k, pace, e, hr, w) in splits)
                SplitRowView(
                  range: k,
                  pace: pace,
                  share: w / 100,
                  elevation: e,
                  heartRate: hr,
                ),
            ],
          )
        : null,
    cardioMuscles: CardioMusclesView(
      rows: [
        for (final (name, v) in muscles)
          (name: name, readiness: v, tone: _band(v)),
      ],
      note: gps
          ? 'Readiness now. The descent loads quads more than the climb.'
          : 'Readiness now. Walking adds a little load to calves and quads.',
    ),
    load: WorkoutLoadView(
      tss: gps ? '118' : '22',
      strain: gps ? '8.9' : '1.4',
      note: 'From heart rate against your threshold, 171 bpm.',
    ),
  );
}

// --- Swim ----------------------------------------------------------------------------------------------------------

/// The swim card: a pool swim, or with [pool] false an open-water one.
WorkoutView sampleSwim({required bool pool}) {
  final pace = pool
      ? const <double>[
          130, 131, 129, 130, 115, 113, 114, 112, 114, //
          113, 115, 112, 126, 127, 125, 136, 137, 135,
        ]
      : series(30, 122, 3, 0.5, 1.4, 2);
  return WorkoutView(
    title: pool ? 'Pool swim' : 'Open water swim',
    sources: 'Garmin',
    meta: pool
        ? 'Wednesday 16 Dec · 7:05 am · 25 m pool'
        : 'Saturday 12 Sep · 8:30 am · 19 °C water',
    map: pool
        ? null
        : routeFromSvg(
            'M70 180 C 120 150, 150 90, 210 70 S 300 80, 296 120 S 220 170, 160 176 S 90 190, 70 180',
          ),
    stats: pool
        ? const [
            StatTile('2,000', 'm'),
            StatTile('41:20', 'moving'),
            StatTile('2:04', 'avg /100 m'),
            StatTile('37', 'avg swolf'),
            StatTile('16', 'strokes /length'),
            StatTile('7.6', 'strain', strain: true),
          ]
        : const [
            StatTile('1,850', 'm'),
            StatTile('37:40', 'moving'),
            StatTile('2:02', 'avg /100 m'),
            StatTile('28', 'strokes /min'),
            StatTile('19 °C', 'water'),
            StatTile('7.1', 'strain', strain: true),
          ],
    swimSets: pool
        ? const SwimSetsView(
            note: '25 m pool · 80 lengths',
            rows: [
              SwimSetView(
                name: 'Warm-up',
                detail: '400 m easy',
                time: '8:40',
                pace: '2:10',
                swolf: '39',
              ),
              SwimSetView(
                name: 'Main',
                detail: '8 × 100 m · 20 s rest',
                time: '15:12',
                pace: '1:54',
                swolf: '35',
                fastest: true,
              ),
              SwimSetView(
                name: 'Pull',
                detail: '400 m with buoy',
                time: '8:24',
                pace: '2:06',
                swolf: '37',
              ),
              SwimSetView(
                name: 'Cool-down',
                detail: '400 m easy',
                time: '9:04',
                pace: '2:16',
                swolf: '40',
              ),
            ],
          )
        : null,
    blocks: [
      ChartBlock(
        title: 'Pace',
        note: pool
            ? 'avg 2:04 · best 1:52 /100 m'
            : 'avg 2:02 · best 1:55 /100 m',
        chart: ChartView(
          min: -140,
          max: -108,
          ticks: const [
            (value: -130, label: '2:10'),
            (value: -115, label: '1:55'),
          ],
          start: '0 m',
          end: pool ? '2,000 m' : '1,850 m',
          lines: _line([for (final v in pace) -v]),
        ),
      ),
      ZonesBlock(
        title: 'Pace zones',
        link: 'CSS 1:52 /100 m ›',
        rows: _zones(
          pool ? [1050, 520, 0, 912, 0] : [340, 1640, 280, 0, 0],
          _swimRanges,
        ),
      ),
    ],
    heartRateNote: const HeartRateNoteView(
      summary: 'avg 132 · max 158 bpm',
      note: 'Wrist heart rate is unreliable in water, so load comes from pace against your CSS.',
    ),
    load: WorkoutLoadView(
      tss: pool ? '64' : '58',
      strain: pool ? '7.6' : '7.1',
      note: 'From swim pace against your critical swim speed.',
    ),
  );
}

// --- Other ---------------------------------------------------------------------------------------------------------

/// The other-workout card: indoor climbing with heart rate, or with [hr] false yoga without.
WorkoutView sampleOther({required bool hr}) => WorkoutView(
  title: hr ? 'Indoor climbing' : 'Yoga',
  sources: hr ? 'Garmin' : 'Health Connect',
  meta: hr ? 'Tuesday 15 Dec · 7:30 pm' : 'Monday 14 Dec · 6:45 am',
  stats: hr
      ? const [
          StatTile('1:34', 'hours'),
          StatTile('128', 'avg bpm'),
          StatTile('6.4', 'strain', strain: true),
        ]
      : const [
          StatTile('45:00', 'duration'),
          StatTile('—', 'avg bpm'),
          StatTile('1.9', 'strain', strain: true),
        ],
  blocks: hr
      ? [
          _heartRate(
            series(36, 122, 18, 0.45, 1.2, 4),
            80,
            180,
            [100, 160],
            '1:34:12',
            'avg 128 · max 171 bpm',
          ),
          ZonesBlock(
            title: 'Heart rate zones',
            link: _threshold,
            rows: _zones([2650, 1500, 900, 470, 132], _hrRanges),
          ),
        ]
      : const [],
  effort: hr
      ? null
      : const EffortView(
          value: 4,
          name: 'Moderate',
          note: 'You could talk in full sentences most of the time.',
        ),
  load: WorkoutLoadView(
    tss: hr ? '72' : '25',
    strain: hr ? '6.4' : '1.9',
    note: hr
        ? 'From heart rate against your threshold, 171 bpm.'
        : '45 min at effort 4 of 10. Change the effort and the load follows.',
  ),
  activityType: hr ? 'Climbing' : 'Yoga',
);
