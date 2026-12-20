// The run-detail and ride-detail cards' invented data, as the endurance screen's view, and the map placeholder the
// run card draws its route over.
import 'package:material_ui/material_ui.dart';
import 'package:pulse/workouts/endurance_view.dart';
import 'package:pulse/workouts/workout_view.dart';

import 'endurance_card_data.dart';

/// A tick at the card's pixel [y] on a plot from [bottom] up to 6.
PlotTick _tick(double y, double bottom, String label) =>
    (at: (bottom - y) / (bottom - 6), label: label);

String _clock(int sec) =>
    '${sec ~/ 60}:${(sec % 60).toString().padLeft(2, '0')}';

List<ZoneRowView> _zones(List<(int, int)> rows, List<String> ranges) => [
  for (final (i, (sec, pct)) in rows.indexed)
    ZoneRowView(
      number: i + 1,
      range: ranges[i],
      time: _clock(sec),
      percent: pct,
    ),
];

SeriesChartView _series(
  String title,
  String note,
  SeriesStyle style,
  List<Offset> line,
  List<PlotTick> ticks, {
  double height = 140,
  List<int>? zones,
  List<ZoneBand> bands = const [],
  String middle = '24 min',
  String end = '47:41',
}) => SeriesChartView(
  title: title,
  note: note,
  style: style,
  line: [line],
  zones: zones == null ? null : [zones],
  bands: bands,
  ticks: ticks,
  middle: middle,
  end: end,
  height: height,
);

// --- Run -------------------------------------------------------------------------------------------------------------

/// The run card's tempo run.
EnduranceView sampleRun() {
  const splits = [
    ('1', '5:20', 30, '140', 1, '+14', '168'),
    ('2', '5:08', 36, '148', 2, '+0', '169'),
    ('3', '4:26', 82, '161', 3, '+0', '178'),
    ('4', '4:26', 82, '163', 4, '+2', '178'),
    ('5', '4:24', 83, '165', 4, '+16', '178'),
    ('6', '4:27', 80, '166', 4, '+9', '178'),
    ('7', '4:24', 84, '167', 4, '+0', '178'),
    ('8', '4:31', 76, '169', 4, '+0', '177'),
    ('9', '5:18', 30, '162', 3, '+4', '170'),
    ('10', '5:17', 30, '152', 2, '+13', '170'),
  ];
  return EnduranceView(
    title: 'Tempo run',
    sources: 'Garmin',
    meta: 'Thursday 17 Dec · 6:42 am · 7 °C, light wind',
    map: const EnduranceMapView(
      points: runRoute,
      heartRateZones: runRouteHrZones,
      paceZones: runRoutePaceZones,
      shades: runRouteShades,
      markers: runRouteMarkers,
      lowLabel: 'Low 14 m',
      highLabel: 'High 38 m',
    ),
    tiles: const [
      EnduranceTile('10.02', 'km'),
      EnduranceTile('47:41', 'time'),
      EnduranceTile('4:46', 'avg /km'),
      EnduranceTile('158', 'avg HR', zone: 3),
      EnduranceTile('11.8', 'strain', strain: true),
      EnduranceTile('+112', 'm elevation'),
    ],
    charts: [
      _series(
        'Heart rate',
        'avg 158 · max 174',
        SeriesStyle.heartRate,
        runHeartRate,
        [
          _tick(111.5, 122, '130'),
          _tick(69.3, 122, '150'),
          _tick(27.1, 122, '170'),
        ],
        zones: runHeartRateZones,
        bands: [
          for (final (zone, low, high) in runHeartRateBands)
            (zone: zone, low: low, high: high),
        ],
      ),
      _series('Pace', 'avg 4:46 · best 4:18 /km', SeriesStyle.pace, runPace, [
        _tick(18.9, 122, '4:20'),
        _tick(70.4, 122, '5:00'),
        _tick(122, 122, '5:40'),
      ]),
      _series(
        'Elevation',
        '+112 m · −112 m',
        SeriesStyle.elevation,
        runElevation,
        [_tick(57.3, 72, '10 m'), _tick(13.3, 72, '40 m')],
        height: 90,
      ),
      _series('Cadence', 'avg 176 spm', SeriesStyle.cadence, runCadence, [
        _tick(58.8, 72, '165'),
        _tick(19.2, 72, '180'),
      ], height: 90),
    ],
    zones: [
      ZonesBlock(
        title: 'Heart-rate zones',
        link: '% of LTHR 172 ›',
        rows: _zones(
          [(453, 16), (368, 13), (623, 22), (1416, 50), (0, 0)],
          const [
            '< 146 bpm · recovery',
            '146–154 · aerobic',
            '155–162 · tempo',
            '163–171 · threshold',
            '172+ · VO2max',
          ],
        ),
      ),
      ZonesBlock(
        title: 'Pace zones',
        link: 'threshold 4:20 /km ›',
        rows: _zones(
          [(0, 0), (1161, 41), (0, 0), (1699, 59), (0, 0)],
          const [
            'slower than 5:35',
            '4:57–5:35',
            '4:37–4:56',
            '4:17–4:36',
            'faster than 4:17',
          ],
        ),
      ),
    ],
    splits: RunSplitsView(
      note: 'per km',
      rows: [
        for (final (km, pace, share, hr, zone, elev, spm) in splits)
          RunSplitView(
            label: km,
            pace: pace,
            share: share / 100,
            heartRate: hr,
            zone: zone,
            elevation: elev,
            cadence: spm,
          ),
      ],
    ),
    recovery: const RecoveryView(
      curve: runRecovery,
      labels: ['171', '−34', '−52'],
      badge: '+7 vs usual',
      message:
          'Dropped 34 bpm in the first minute; your usual is 27. A faster drop than usual is a sign of good '
          'fitness and recovery.',
      trend: runRecoveryTrend,
    ),
    performance: const [
      FigureRow(
        'Training effect',
        '3.6',
        note: 'Aerobic · threshold',
        tone: FigureTone.strain,
      ),
      FigureRow('Anaerobic effect', '1.4', note: 'Little high-intensity work'),
      FigureRow(
        'Aerobic decoupling',
        '3.4%',
        note: 'Pace:HR, first vs second half of the tempo block. Under 5% means good endurance',
        tone: FigureTone.good,
      ),
      FigureRow('TRIMP', '118', note: 'Heart-rate training load'),
      FigureRow(
        'Performance condition',
        '+2',
        note: 'Garmin, at 10 min',
        tone: FigureTone.good,
      ),
      FigureRow('Running power', '312 · 318 W', note: 'avg · normalised'),
    ],
    dynamics: const [
      EnduranceTile('1.29 m', 'Stride length'),
      EnduranceTile('238 ms', 'Ground contact'),
      EnduranceTile('49.6%', 'GCT balance left'),
      EnduranceTile('8.4 cm', 'Vert. oscillation'),
      EnduranceTile('6.5%', 'Vertical ratio'),
      EnduranceTile('176', 'Cadence spm'),
    ],
    dynamicsNote: 'from HRM-Pro',
    effect: const EffectView(
      muscles: [
        (name: 'Calves', drop: '−18%', heavy: true),
        (name: 'Quads', drop: '−12%', heavy: true),
        (name: 'Hamstrings', drop: '−8%', heavy: false),
        (name: 'Glutes', drop: '−6%', heavy: false),
      ],
      note: 'Muscle readiness drops from running too: 112 m of descent loads the quads. Counted in Train.',
      rows: [
        FigureRow(
          'Strain',
          '+11.8',
          note: 'Added to Thursday',
          tone: FigureTone.strain,
        ),
        FigureRow('Energy', '690 kcal', note: '≈ 120 g carbs, 40 g fat'),
        FigureRow(
          'Glycogen after',
          '48%',
          note: 'Estimated',
          tone: FigureTone.mid,
        ),
        FigureRow('Fluid loss', '≈ 0.8 L', note: 'Estimated at 7 °C'),
      ],
    ),
  );
}

/// The placeholder map the run card draws its route over: streets, a river and Riverside Park.
class RunMapBackdrop extends StatelessWidget {
  const RunMapBackdrop({super.key});

  @override
  Widget build(BuildContext context) =>
      CustomPaint(painter: _RunBackdropPainter());
}

class _RunBackdropPainter extends CustomPainter {
  @override
  void paint(Canvas canvas, Size size) {
    canvas
      ..scale(size.width / 358, size.height / 244)
      ..clipRect(const Rect.fromLTWH(0, 0, 358, 244))
      ..drawRect(
        const Rect.fromLTWH(0, 0, 358, 244),
        Paint()..color = const Color(0xFF111513),
      );
    final street = Paint()..color = const Color(0xFF1D2320);
    for (final (a, b, w) in const [
      (Offset(20, 0), Offset(60, 244), 3.0),
      (Offset(96, 0), Offset(136, 244), 2.0),
      (Offset(170, 0), Offset(210, 244), 4.0),
      (Offset(250, 0), Offset(290, 244), 2.0),
      (Offset(320, 0), Offset(360, 244), 3.0),
      (Offset(0, 40), Offset(358, 10), 2.0),
      (Offset(0, 110), Offset(358, 80), 3.0),
      (Offset(0, 190), Offset(358, 160), 2.0),
      (Offset(0, 250), Offset(358, 220), 4.0),
    ]) {
      canvas.drawLine(a, b, street..strokeWidth = w);
    }
    // M0 214 C 80 196, 140 236, 220 214 S 330 190, 358 204 L358 244 L0 244 Z
    canvas
      ..drawPath(
        Path()
          ..moveTo(0, 214)
          ..cubicTo(80, 196, 140, 236, 220, 214)
          ..cubicTo(300, 192, 330, 190, 358, 204)
          ..lineTo(358, 244)
          ..lineTo(0, 244)
          ..close(),
        Paint()..color = const Color(0xFF132029),
      )
      ..drawOval(
        Rect.fromCenter(center: const Offset(180, 120), width: 156, height: 80),
        Paint()..color = const Color(0xFF14201A),
      );
    final painter = TextPainter(
      text: const TextSpan(
        text: 'Riverside Park',
        style: TextStyle(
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
      ..paint(canvas, Offset(180 - painter.width / 2, 124 - baseline))
      ..dispose();
  }

  @override
  bool shouldRepaint(_RunBackdropPainter old) => false;
}

// --- Ride ------------------------------------------------------------------------------------------------------------

/// The ride card's indoor VO2max intervals.
EnduranceView sampleRide() {
  const intervals = [
    (312, 35, '109%', '158', '168', '93'),
    (315, 40, '111%', '163', '172', '93'),
    (318, 45, '112%', '166', '175', '94'),
    (314, 38, '110%', '168', '177', '93'),
    (309, 30, '108%', '169', '178', '92'),
  ];
  return EnduranceView(
    title: 'VO2max intervals',
    sources: 'Garmin',
    meta: 'Tuesday 15 Dec · 6:05 pm · Indoor cycling',
    power: PowerChartView(
      bars: ridePower,
      zones: ridePowerZones,
      heartRate: const [rideHeartRate],
      ftp: (132 - 42.2) / 126,
      ftpLabel: 'FTP 285',
      ticks: [
        _tick(100.5, 132, '100'),
        _tick(69, 132, '200'),
        _tick(37.5, 132, '300'),
      ],
      middle: '29 min',
      end: '58:10',
      badge: 'Indoor · no GPS',
      device: 'Smart trainer · power from trainer',
    ),
    tiles: const [
      EnduranceTile('58:10', 'time'),
      EnduranceTile('214 W', 'avg power'),
      EnduranceTile('246 W', 'normalised', zone: 3),
      EnduranceTile('0.86', 'intensity factor'),
      EnduranceTile('72', 'TSS'),
      EnduranceTile('14.6', 'strain', strain: true),
    ],
    zones: [
      ZonesBlock(
        title: 'Power zones',
        link: 'Coggan · FTP 285 ›',
        rows: _zones(
          [(1590, 46), (660, 19), (30, 1), (60, 2), (1140, 33), (0, 0), (0, 0)],
          const [
            '< 159 W · recovery',
            '159–215 W · endurance',
            '216–258 W · tempo',
            '259–301 W · threshold',
            '302–343 W · VO2max',
            '344–429 W · anaerobic',
            '430+ W · neuromuscular',
          ],
        ),
      ),
      ZonesBlock(
        title: 'Heart-rate zones',
        link: 'cycling LTHR 166 ›',
        rows: _zones(
          [(1470, 42), (540, 15), (450, 13), (510, 15), (520, 15)],
          const ['< 141 bpm', '141–149', '150–157', '158–165', '166+'],
        ),
      ),
    ],
    intervals: IntervalsView(
      summary: '5 × 4 min · 3 min easy',
      rows: [
        for (final (i, (w, share, ftp, hr, max, rpm)) in intervals.indexed)
          IntervalView(
            number: i + 1,
            power: '$w W',
            share: share / 100,
            zone: 5,
            ftp: ftp,
            heartRate: hr,
            maxHeartRate: max,
            cadence: rpm,
          ),
      ],
      note: 'Power held within 3%, heart rate climbed 11 bpm across the set: normal cardiac drift for VO2max work.',
    ),
    powerCurve: PowerCurveView(
      labels: const ['5s', '30s', '1m', '5m', '10m', '20m', '60m'],
      ride: ridePowerCurve,
      best: ridePowerBest,
      ticks: [
        _tick(105.5, 112, '200'),
        _tick(62.6, 112, '400'),
        _tick(19.8, 112, '800'),
      ],
      mark: 3,
      markLabel: '331 W · 90-day best',
      note: 'this ride vs 90-day best (dashed)',
    ),
    thresholdHint: const ThresholdHintView(
      title: 'Your FTP may be higher',
      message: 'A 5-minute best of 331 W usually goes with an FTP near 290–300 W. Review zones ›',
    ),
    recovery: const RecoveryView(
      curve: rideRecovery,
      labels: ['170', '−31', '−49'],
      badge: '+4 vs usual',
      message:
          'Dropped 31 bpm in the first minute; your usual is 27. A faster drop than usual is a sign of good '
          'fitness and recovery.',
      trend: rideRecoveryTrend,
    ),
    performance: const [
      FigureRow(
        'Training effect',
        '3.9',
        note: 'Aerobic · VO2max',
        tone: FigureTone.strain,
      ),
      FigureRow(
        'Anaerobic effect',
        '2.6',
        note: 'Hard efforts above threshold',
        tone: FigureTone.strain,
      ),
      FigureRow(
        'Variability index',
        '1.15',
        note: 'NP ÷ average power; intervals run high',
      ),
      FigureRow('Efficiency factor', '1.68', note: 'NP ÷ average HR'),
      FigureRow(
        'Power:HR decoupling',
        '4.1%',
        note: 'First vs second half',
        tone: FigureTone.good,
      ),
      FigureRow('Work', '747 kJ', note: 'Mechanical energy'),
      FigureRow(
        'Power to weight',
        '4.0 W/kg',
        note: 'Interval average at 78.4 kg',
      ),
      FigureRow('Cadence', '89 · 93 rpm', note: 'avg · in intervals'),
    ],
    effect: const EffectView(
      muscles: [
        (name: 'Quads', drop: '−14%', heavy: true),
        (name: 'Glutes', drop: '−9%', heavy: false),
        (name: 'Calves', drop: '−4%', heavy: false),
      ],
      note: 'Cycling is almost all concentric, so it costs the legs much less than running the same strain.',
      rows: [
        FigureRow(
          'Strain',
          '+14.6',
          note: 'Added to Tuesday',
          tone: FigureTone.strain,
        ),
        FigureRow('Energy', '≈ 750 kcal', note: '747 kJ at ~24% efficiency'),
        FigureRow(
          'Carbs used',
          '≈ 150 g',
          note: 'Estimated; mostly from glycogen',
          tone: FigureTone.mid,
        ),
      ],
    ),
  );
}
