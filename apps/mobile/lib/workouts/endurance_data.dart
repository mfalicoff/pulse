/// A run's or a ride's detail from `pulse-api`'s answers, worded and placed for the run and ride screens. The server
/// computes every metric and score; this only words them, scales them into the plots and orders them.
library;

import 'dart:math' as math;
import 'dart:ui' show Offset;

import '../api/api.g.dart';
import '../routines/muscles.dart';
import '../scores/score_data.dart' show oneDecimal, thousands;
import 'endurance_view.dart';
import 'workout_data.dart';
import 'workout_view.dart';

const _weekdays = [
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
  'Sunday',
];

/// Whether a workout's type says it was ridden or run indoors: a trainer or a treadmill.
bool isIndoor(Workout w) {
  final type = w.typeKey.toLowerCase();
  return type.contains('indoor') ||
      type.contains('virtual') ||
      type.contains('treadmill') ||
      type.contains('trainer');
}

/// A signed whole number with a real minus: "+14", "+0", "−12".
String signedWhole(num v) {
  final r = v.round();
  return r < 0 ? '−${-r}' : '+$r';
}

/// The zone [v] falls in among [zones], each from its `low` to its `high`, both included; below the first, the
/// first, and above the last, the last.
int? zoneOf(double v, List<({int number, int? low, int? high})> zones) {
  if (zones.isEmpty) return null;
  for (final z in zones) {
    final low = z.low;
    final high = z.high;
    if ((low == null || v >= low) && (high == null || v < high + 1)) {
      return z.number;
    }
  }
  return v < (zones.first.low ?? zones.first.high ?? 0)
      ? zones.first.number
      : zones.last.number;
}

/// A pace zone for [secondsPerKm]: zone 1 the slowest.
int? paceZoneOf(
  double secondsPerKm,
  List<({int number, int? low, int? high})> zones,
) {
  for (final z in zones) {
    final a = z.low;
    final b = z.high;
    final slow = a == null || b == null ? (a ?? b) : math.max(a, b);
    final fast = a == null || b == null ? null : math.min(a, b);
    if (a != null && b != null) {
      if (secondsPerKm <= slow! && secondsPerKm >= fast!) return z.number;
    } else if (z.number == zones.first.number) {
      if (slow != null && secondsPerKm >= slow) return z.number;
    } else if (slow != null && secondsPerKm <= slow) {
      return z.number;
    }
  }
  return null;
}

/// Zones by number, each from its `low` to its `high`.
typedef ZoneRanges = List<({int number, int? low, int? high})>;

ZoneRanges _bounds(
  WorkoutMetrics? metrics,
  Zones? zones,
  bool Function(ZoneKind) kind,
) {
  final counted = metrics?.timeInZones.where((t) => kind(t.kind)).firstOrNull;
  if (counted != null && counted.zones.isNotEmpty) {
    return [
      for (final z in counted.zones)
        (number: z.number, low: z.low, high: z.high),
    ];
  }
  final set = zones?.kinds.where((k) => kind(k.kind)).firstOrNull?.zones;
  return [
    for (final z in set ?? const <Zone>[])
      (number: z.number, low: z.low, high: z.high),
  ];
}

bool _runHr(ZoneKind k) => k == ZoneKind.heartRateRunning;
bool _rideHr(ZoneKind k) => k == ZoneKind.heartRateCycling;
bool _power(ZoneKind k) => k == ZoneKind.power;
bool _pace(ZoneKind k) => k == ZoneKind.runPace;

// --- Plots ---------------------------------------------------------------------------------------------------------

/// A plot's range, padded around [low]–[high], with ticks every [step] inside it.
({double min, double max, List<double> ticks}) plotRange(
  double low,
  double high,
  double step, {
  double pad = 0,
}) {
  var min = low - pad;
  var max = high + pad;
  if (max - min < step) {
    final mid = (min + max) / 2;
    min = mid - step / 2;
    max = mid + step / 2;
  }
  final ticks = <double>[
    for (var t = (min / step).ceil() * step; t <= max; t += step) t.toDouble(),
  ];
  return (min: min, max: max, ticks: ticks);
}

/// [stream]'s samples as stretches across [duration], y scaled from [min] (0) to [max] (1); a gap longer than two
/// samples splits the line.
List<List<Offset>> scaledStretches(
  WorkoutStream stream,
  int duration,
  int interval,
  double min,
  double max, [
  double Function(double)? value,
]) {
  final span = max - min;
  return [
    for (final s in stretches(stream, duration, interval, value))
      [
        for (final p in s)
          Offset(p.dx, span == 0 ? 0.5 : ((p.dy - min) / span).clamp(0.0, 1.0)),
      ],
  ];
}

String _middle(int duration) => '${(duration / 120).round()} min';

/// The heart rate chart, its line in zone colours over the zones' bands.
SeriesChartView? heartRateSeries(
  WorkoutStreamSet set,
  ZoneRanges zones,
  Workout w,
) {
  final hr = set.heartRateBpm;
  if (hr == null || hr.values.length < 2) return null;
  final low = hr.values.reduce(math.min);
  final high = hr.values.reduce(math.max);
  final range = plotRange(low, high, 20, pad: 5);
  final span = range.max - range.min;
  double at(double v) => ((v - range.min) / span).clamp(0.0, 1.0);
  final raw = stretches(hr, set.durationS, set.intervalS);
  final avg = w.avgHrBpm;
  final max = w.maxHrBpm;
  return SeriesChartView(
    title: 'Heart rate',
    note: avg == null
        ? null
        : max == null
        ? 'avg ${avg.round()}'
        : 'avg ${avg.round()} · max ${max.round()}',
    style: SeriesStyle.heartRate,
    line: [
      for (final s in raw) [for (final p in s) Offset(p.dx, at(p.dy))],
    ],
    zones: [
      for (final s in raw)
        [
          for (var i = 1; i < s.length; i++)
            zoneOf((s[i - 1].dy + s[i].dy) / 2, zones) ?? 1,
        ],
    ],
    bands: [
      for (final (i, z) in zones.indexed)
        (
          zone: z.number,
          low: i == 0 || z.low == null ? 0.0 : at(z.low!.toDouble()),
          high: i == zones.length - 1 || z.high == null
              ? 1.0
              : at(z.high! + 1.0),
        ),
    ],
    ticks: [for (final t in range.ticks) (at: at(t), label: '${t.round()}')],
    middle: _middle(set.durationS),
    end: stopwatch(set.durationS),
  );
}

/// The pace chart, faster higher, in the user's unit.
SeriesChartView? paceSeries(WorkoutStreamSet set, WorkoutDetail detail) {
  final pace = set.paceSPerKm;
  if (pace == null || pace.values.length < 2) return null;
  final per = detail.distanceUnit == DistanceUnit.mi ? 1.609344 : 1.0;
  final values = [for (final v in pace.values) v * per];
  final low = values.reduce(math.min);
  final high = values.reduce(math.max);
  final range = plotRange(low, high, 40, pad: 10);
  final span = range.max - range.min;
  double at(double v) => ((range.max - v) / span).clamp(0.0, 1.0);
  final unit = detail.distanceUnit == DistanceUnit.mi ? '/mi' : '/km';
  final w = detail.workout;
  final distance = w.distanceM;
  final moving = detail.metrics?.movingS ?? w.durationS;
  final avg = distance == null || distance <= 0
      ? null
      : moving / distance * 1000 * per;
  return SeriesChartView(
    title: 'Pace',
    note: [
      if (avg != null) 'avg ${paceClock(avg)}',
      'best ${paceClock(low)} $unit',
    ].join(' · '),
    style: SeriesStyle.pace,
    line: [
      for (final s in stretches(
        pace,
        set.durationS,
        set.intervalS,
        (v) => v * per,
      ))
        [for (final p in s) Offset(p.dx, at(p.dy))],
    ],
    ticks: [for (final t in range.ticks) (at: at(t), label: paceClock(t))],
    middle: _middle(set.durationS),
    end: stopwatch(set.durationS),
  );
}

/// The elevation chart, filled, with "+112 m · −112 m".
SeriesChartView? elevationSeries(WorkoutStreamSet set, WorkoutDetail detail) {
  final alt = set.altitudeM;
  if (alt == null || alt.values.length < 2) return null;
  final low = alt.values.reduce(math.min);
  final high = alt.values.reduce(math.max);
  final step = high - low > 300
      ? 100.0
      : high - low > 60
      ? 30.0
      : 10.0;
  final range = plotRange(low, high, step, pad: step / 2);
  final up = detail.recorded?.ascentM;
  final down = detail.recorded?.descentM;
  return SeriesChartView(
    title: 'Elevation',
    note: up == null || down == null
        ? null
        : '+${up.round()} m · −${down.round()} m',
    style: SeriesStyle.elevation,
    line: scaledStretches(
      alt,
      set.durationS,
      set.intervalS,
      range.min,
      range.max,
    ),
    ticks: [
      for (final t in [
        range.ticks.first,
        if (range.ticks.length > 1) range.ticks.last,
      ])
        (
          at: (t - range.min) / (range.max - range.min),
          label: '${t.round()} m',
        ),
    ],
    middle: _middle(set.durationS),
    end: stopwatch(set.durationS),
    height: 90,
  );
}

/// The cadence chart, with "avg 176 spm" ("rpm" on a bike).
SeriesChartView? cadenceSeries(
  WorkoutStreamSet set,
  WorkoutDetail detail, {
  required bool run,
}) {
  final cadence = set.cadence;
  if (cadence == null || cadence.values.length < 2) return null;
  final values = [
    for (final v in cadence.values)
      if (v > 0) v,
  ];
  if (values.length < 2) return null;
  final low = values.reduce(math.min);
  final high = values.reduce(math.max);
  final range = plotRange(low, high, 15, pad: 3);
  final avg = detail.recorded?.avgCadence;
  return SeriesChartView(
    title: 'Cadence',
    note: avg == null ? null : 'avg ${avg.round()} ${run ? 'spm' : 'rpm'}',
    style: SeriesStyle.cadence,
    line: scaledStretches(
      cadence,
      set.durationS,
      set.intervalS,
      range.min,
      range.max,
    ),
    ticks: [
      for (final t in range.ticks)
        (at: (t - range.min) / (range.max - range.min), label: '${t.round()}'),
    ],
    middle: _middle(set.durationS),
    end: stopwatch(set.durationS),
    height: 90,
  );
}

/// The ride's power in [bars] bars coloured by power zone, its heart rate on its own scale over them, and the FTP.
PowerChartView? powerChart(
  WorkoutStreamSet set,
  ZoneRanges zones,
  int? ftp, {
  required bool indoor,
  int bars = 116,
}) {
  final power = set.powerW;
  if (power == null || power.values.length < 2 || set.durationS <= 0) {
    return null;
  }
  List<double?> bucket(WorkoutStream s) {
    final sums = List<double>.filled(bars, 0);
    final counts = List<int>.filled(bars, 0);
    for (var i = 0; i < s.timeS.length && i < s.values.length; i++) {
      final b = (s.timeS[i] / set.durationS * bars).floor().clamp(0, bars - 1);
      sums[b] += s.values[i];
      counts[b]++;
    }
    return [
      for (var b = 0; b < bars; b++)
        counts[b] == 0 ? null : sums[b] / counts[b],
    ];
  }

  final watts = bucket(power);
  final peak = [
    for (final w in watts) ?w,
    ?ftp?.toDouble(),
  ].fold<double>(0, math.max);
  final step = peak > 450 ? 200.0 : 100.0;
  final top = ((peak * 1.1) / step).ceil() * step;
  double at(double v) => top <= 0 ? 0 : (v / top).clamp(0.0, 1.0);
  final hr = set.heartRateBpm == null ? null : bucket(set.heartRateBpm!);
  final beats = [for (final v in hr ?? const <double?>[]) ?v];
  final hrLow = beats.isEmpty ? 0.0 : beats.reduce(math.min);
  final hrHigh = beats.isEmpty ? 0.0 : beats.reduce(math.max);
  final heartRate = <List<Offset>>[];
  var current = <Offset>[];
  for (final (i, v) in (hr ?? const <double?>[]).indexed) {
    if (v == null) {
      if (current.isNotEmpty) heartRate.add(current);
      current = [];
      continue;
    }
    final share = hrHigh == hrLow ? 0.5 : (v - hrLow) / (hrHigh - hrLow);
    current.add(Offset(i / bars, 0.15 + 0.75 * share));
  }
  if (current.isNotEmpty) heartRate.add(current);
  return PowerChartView(
    bars: [for (final w in watts) at(w ?? 0)],
    zones: [for (final w in watts) w == null ? 1 : zoneOf(w, zones) ?? 1],
    heartRate: heartRate,
    ftp: ftp == null ? null : at(ftp.toDouble()),
    ftpLabel: ftp == null ? null : 'FTP $ftp',
    ticks: [
      for (var t = step; t < top; t += step) (at: at(t), label: '${t.round()}'),
    ],
    middle: _middle(set.durationS),
    end: stopwatch(set.durationS),
    badge: indoor ? 'Indoor · no GPS' : null,
  );
}

// --- The map -------------------------------------------------------------------------------------------------------

/// The route fitted into the 358 × 244 map with 32 points to spare, its stretches' zones and elevation, and where
/// each whole kilometre (or mile) was reached.
EnduranceMapView? enduranceMap(
  WorkoutRoute? route,
  DistanceUnit unit, {
  required bool run,
}) {
  final points = route?.points ?? const <WorkoutRoutePoint>[];
  if (points.length < 2) return null;
  final lat0 =
      points.fold<double>(0, (s, p) => s + p.latitudeDeg) / points.length;
  final k = math.cos(lat0 * math.pi / 180);
  final xs = [for (final p in points) p.longitudeDeg * k];
  final ys = [for (final p in points) -p.latitudeDeg];
  final minX = xs.reduce(math.min);
  final maxX = xs.reduce(math.max);
  final minY = ys.reduce(math.min);
  final maxY = ys.reduce(math.max);
  const w = 358.0;
  const h = 244.0;
  const pad = 32.0;
  final spanX = maxX - minX;
  final spanY = maxY - minY;
  final scale = math.min(
    spanX == 0 ? double.infinity : (w - 2 * pad) / spanX,
    spanY == 0 ? double.infinity : (h - 2 * pad) / spanY,
  );
  final s = scale.isFinite ? scale : 0.0;
  final offX = (w - spanX * s) / 2;
  final offY = (h - spanY * s) / 2;
  final at = [
    for (var i = 0; i < points.length; i++)
      Offset((offX + (xs[i] - minX) * s) / w, (offY + (ys[i] - minY) * s) / h),
  ];
  final tail = points.sublist(1);
  final hasHr = tail.any((p) => p.heartRateZone != null);
  final hasPace = run && tail.any((p) => p.paceZone != null);
  final altitudes = [for (final p in points) ?p.altitudeM];
  final low = altitudes.isEmpty ? 0.0 : altitudes.reduce(math.min);
  final high = altitudes.isEmpty ? 0.0 : altitudes.reduce(math.max);
  final split = unit == DistanceUnit.mi ? 1609.344 : 1000.0;
  final markers = <Offset>[];
  for (var i = 1; i < points.length; i++) {
    final a = points[i - 1].distanceM;
    final b = points[i].distanceM;
    if (a == null || b == null || b <= a) continue;
    for (var n = (a / split).floor() + 1; n * split <= b; n++) {
      final t = (n * split - a) / (b - a);
      markers.add(Offset.lerp(at[i - 1], at[i], t)!);
    }
  }
  return EnduranceMapView(
    points: at,
    heartRateZones: hasHr ? [for (final p in tail) p.heartRateZone ?? 0] : null,
    paceZones: hasPace ? [for (final p in tail) p.paceZone ?? 0] : null,
    shades: altitudes.length < 2 || high - low < 1
        ? null
        : [for (final p in tail) ((p.altitudeM ?? low) - low) / (high - low)],
    markers: markers,
    lowLabel: 'Low ${low.round()} m',
    highLabel: 'High ${high.round()} m',
  );
}

// --- Zones ---------------------------------------------------------------------------------------------------------

const _hrNames = ['recovery', 'aerobic', 'tempo', 'threshold', 'VO2max'];
const _powerNames = [
  'recovery',
  'endurance',
  'tempo',
  'threshold',
  'VO2max',
  'anaerobic',
  'neuromuscular',
];

List<ZoneRowView> _zoneRows(
  TimeInZones counted,
  String Function(ZoneTime z, int i) range,
) {
  final total = counted.zones.fold(0, (sum, z) => sum + z.seconds);
  return [
    for (final (i, z) in counted.zones.indexed)
      ZoneRowView(
        number: z.number,
        range: range(z, i),
        time: stopwatch(z.seconds),
        percent: total == 0 ? 0 : (z.seconds / total * 100).round(),
      ),
  ];
}

/// The time in heart rate zones: with the zones' names on a run, as the run card has them.
ZonesBlock? heartRateZones(
  WorkoutMetrics? metrics,
  Zones? zones, {
  required bool run,
}) {
  final kind = run ? _runHr : _rideHr;
  final counted = metrics?.timeInZones.where((t) => kind(t.kind)).firstOrNull;
  if (counted == null || counted.zones.isEmpty) return null;
  final n = counted.zones.length;
  final lthr = zones?.kinds
      .where((k) => kind(k.kind))
      .firstOrNull
      ?.thresholds
      .lthrBpm
      ?.value;
  return ZonesBlock(
    title: 'Heart-rate zones',
    link: lthr == null
        ? 'Zones ›'
        : run
        ? '% of LTHR $lthr ›'
        : 'cycling LTHR $lthr ›',
    rows: _zoneRows(counted, (z, i) {
      final bounds = switch ((z.low, z.high)) {
        (_, final high?) when i == 0 => '< ${high + 1} bpm',
        (final low?, _) when i == n - 1 => '$low+',
        (final low?, final high?) => '$low–$high',
        (final low?, null) => '$low+',
        (null, final high?) => '< ${high + 1} bpm',
        (null, null) => '',
      };
      return run && i < _hrNames.length ? '$bounds · ${_hrNames[i]}' : bounds;
    }),
  );
}

/// The time in run pace zones, in the user's unit.
ZonesBlock? paceZones(
  WorkoutMetrics? metrics,
  Zones? zones,
  DistanceUnit unit,
) {
  final counted = metrics?.timeInZones.where((t) => _pace(t.kind)).firstOrNull;
  if (counted == null || counted.zones.isEmpty) return null;
  final per = unit == DistanceUnit.mi ? 1.609344 : 1.0;
  String p(int s) => paceClock(s * per);
  final threshold = zones?.kinds
      .where((k) => _pace(k.kind))
      .firstOrNull
      ?.thresholds
      .thresholdPaceSPerKm
      ?.value;
  final n = counted.zones.length;
  return ZonesBlock(
    title: 'Pace zones',
    link: threshold == null
        ? 'Zones ›'
        : 'threshold ${p(threshold)} ${unit == DistanceUnit.mi ? '/mi' : '/km'} ›',
    rows: _zoneRows(counted, (z, i) {
      return switch ((z.low, z.high)) {
        (final a?, final b?) => '${p(math.min(a, b))}–${p(math.max(a, b))}',
        (final a?, null) || (null, final a?) =>
          i == 0
              ? 'slower than ${p(a)}'
              : i == n - 1
              ? 'faster than ${p(a)}'
              : p(a),
        (null, null) => '',
      };
    }),
  );
}

/// The time in power zones, named, with the method and FTP.
ZonesBlock? powerZones(WorkoutMetrics? metrics, Zones? zones) {
  final counted = metrics?.timeInZones.where((t) => _power(t.kind)).firstOrNull;
  if (counted == null || counted.zones.isEmpty) return null;
  final ftp = zones?.kinds
      .where((k) => _power(k.kind))
      .firstOrNull
      ?.thresholds
      .ftpW
      ?.value;
  final n = counted.zones.length;
  return ZonesBlock(
    title: 'Power zones',
    link: ftp == null ? 'Zones ›' : 'Coggan · FTP $ftp ›',
    rows: _zoneRows(counted, (z, i) {
      final bounds = switch ((z.low, z.high)) {
        (_, final high?) when i == 0 => '< ${high + 1} W',
        (final low?, _) when i == n - 1 => '$low+ W',
        (final low?, final high?) => '$low–$high W',
        (final low?, null) => '$low+ W',
        (null, final high?) => '< ${high + 1} W',
        (null, null) => '',
      };
      return i < _powerNames.length ? '$bounds · ${_powerNames[i]}' : bounds;
    }),
  );
}

// --- Tables --------------------------------------------------------------------------------------------------------

/// The splits, a few at a time past 21 so a marathon still fits: "per km", "per 2 km".
RunSplitsView? runSplits(
  WorkoutMetrics? metrics,
  DistanceUnit unit,
  ZoneRanges hrZones,
) {
  final splits = metrics?.splits ?? const <WorkoutSplit>[];
  if (splits.length < 2) return null;
  final group = (splits.length / 21).ceil();
  final groups = <List<WorkoutSplit>>[
    for (var i = 0; i < splits.length; i += group)
      splits.sublist(i, math.min(i + group, splits.length)),
  ];
  final per = metrics!.splitM;
  double weighted(List<WorkoutSplit> g, double? Function(WorkoutSplit) f) {
    final timed = g.where((x) => f(x) != null);
    final time = timed.fold<double>(0, (s, x) => s + x.timeS);
    return time == 0
        ? double.nan
        : timed.fold<double>(0, (s, x) => s + f(x)! * x.timeS) / time;
  }

  final rows = [
    for (final g in groups)
      (
        label: '${g.last.number}',
        pace: () {
          final d = g.fold<double>(0, (s, x) => s + x.distanceM);
          final t = g.fold<double>(0, (s, x) => s + x.timeS);
          return d <= 0 ? 0.0 : t / d * per;
        }(),
        hr: weighted(g, (x) => x.avgHrBpm),
        cadence: weighted(g, (x) => x.avgCadence),
        climb: g.fold<double>(
          0,
          (s, x) => s + (x.ascentM ?? 0) - (x.descentM ?? 0),
        ),
      ),
  ];
  final paces = [
    for (final r in rows)
      if (r.pace > 0) r.pace,
  ];
  final slowest = paces.isEmpty ? 0.0 : paces.reduce(math.max);
  final fastest = paces.isEmpty ? 0.0 : paces.reduce(math.min);
  final unitName = unit == DistanceUnit.mi ? 'mi' : 'km';
  return RunSplitsView(
    note: group == 1 ? 'per $unitName' : 'per $group $unitName',
    unit: unitName.toUpperCase(),
    rows: [
      for (final r in rows)
        RunSplitView(
          label: r.label,
          pace: paceClock(r.pace),
          share: slowest == fastest
              ? 0.5
              : 0.3 + 0.54 * (slowest - r.pace) / (slowest - fastest),
          heartRate: r.hr.isNaN ? '—' : '${r.hr.round()}',
          zone: r.hr.isNaN ? null : zoneOf(r.hr, hrZones),
          elevation: signedWhole(r.climb),
          cadence: r.cadence.isNaN ? '—' : '${r.cadence.round()}',
        ),
    ],
  );
}

/// A structured ride's work laps, with what they were and how they held up.
IntervalsView? intervals(WorkoutMetrics? metrics, ZoneRanges powerZones) {
  final laps = metrics?.laps ?? const <WorkoutLap>[];
  final work = [
    for (final l in laps)
      if (l.intensity == 'active' && l.avgPowerW != null) l,
  ];
  if (work.length < 2) return null;
  final easy = [
    for (final l in laps)
      if (l.intensity == 'rest' || l.intensity == 'recovery') ?l.timerS,
  ];
  final watts = [for (final l in work) l.avgPowerW!];
  final low = watts.reduce(math.min);
  final high = watts.reduce(math.max);
  final mean = watts.reduce((a, b) => a + b) / watts.length;
  final timers = [for (final l in work) ?l.timerS];
  String minutes(List<double> s) =>
      '${(s.reduce((a, b) => a + b) / s.length / 60).round()} min';
  final first = work.first.avgHrBpm;
  final last = work.last.avgHrBpm;
  final spread = mean == 0 ? 0 : ((high - low) / mean * 100).round();
  final zone = zoneOf(mean, powerZones);
  final note = first == null || last == null
      ? 'Power held within ${math.max(1, spread)}%.'
      : last >= first
      ? 'Power held within ${math.max(1, spread)}%, heart rate climbed ${(last - first).round()} bpm across the set'
            '${zone != null && zone >= 4 && spread <= 5 && zone - 1 < _powerNames.length ? ': normal cardiac drift for ${_powerNames[zone - 1]} work.' : '.'}'
      : 'Power held within ${math.max(1, spread)}%, heart rate fell ${(first - last).round()} bpm across the set.';
  return IntervalsView(
    summary: [
      if (timers.isNotEmpty)
        '${work.length} × ${minutes(timers)}'
      else
        '${work.length} intervals',
      if (easy.isNotEmpty) '${minutes(easy)} easy',
    ].join(' · '),
    rows: [
      for (final (i, l) in work.indexed)
        IntervalView(
          number: i + 1,
          power: '${l.avgPowerW!.round()} W',
          share: high == low
              ? 0.35
              : 0.3 + 0.15 * (l.avgPowerW! - low) / (high - low),
          zone: zoneOf(l.avgPowerW!, powerZones) ?? 1,
          ftp: l.ftpPct == null ? '—' : '${l.ftpPct!.round()}%',
          heartRate: l.avgHrBpm == null ? '—' : '${l.avgHrBpm!.round()}',
          maxHeartRate: l.maxHrBpm == null ? '—' : '${l.maxHrBpm!.round()}',
          cadence: l.avgCadence == null ? '—' : '${l.avgCadence!.round()}',
        ),
    ],
    note: note,
  );
}

const _curveDurations = [5, 30, 60, 300, 600, 1200, 3600];
const _curveLabels = ['5s', '30s', '1m', '5m', '10m', '20m', '60m'];

/// The ride's best power at 5 s to 60 min on a doubling scale. The API has no 90-day best yet, so there's no dashed
/// line to compare with.
PowerCurveView? powerCurve(WorkoutMetrics? metrics) {
  final curve = metrics?.powerCurve ?? const <PowerCurvePoint>[];
  final by = {for (final p in curve) p.durationS: p.watts};
  final values = [for (final d in _curveDurations) by[d]];
  final known = [
    for (final v in values)
      if (v != null && v > 0) v,
  ];
  if (known.length < 2) return null;
  final lo = math.log(known.reduce(math.min)) / math.ln2 - 0.15;
  final hi = math.log(known.reduce(math.max)) / math.ln2 + 0.15;
  double at(double w) =>
      ((math.log(w) / math.ln2 - lo) / (hi - lo)).clamp(0.0, 1.0);
  final ticks = <PlotTick>[
    for (var t = 100.0; t < 4000; t *= 2)
      if (math.log(t) / math.ln2 >= lo && math.log(t) / math.ln2 <= hi)
        (at: at(t), label: '${t.round()}'),
  ];
  return PowerCurveView(
    labels: _curveLabels,
    ride: [for (final v in values) v == null || v <= 0 ? null : at(v)],
    ticks: ticks,
  );
}

/// A pending FTP suggestion detected on the ride's date.
ThresholdHintView? ftpHint(Zones? zones, Workout w) {
  final s = zones?.suggestions
      .where(
        (s) =>
            s.kind == ZoneKind.power &&
            s.threshold == ThresholdName.ftpW &&
            s.detectedOn == w.localDate,
      )
      .lastOrNull;
  if (s == null) return null;
  final current = s.current;
  final best = s.basis['best_5min_w'];
  final low = (s.value / 10).floor() * 10;
  final near = low == s.value ? '$low W' : '$low–${low + 10} W';
  return ThresholdHintView(
    title: current != null && s.value < current
        ? 'Your FTP may be lower'
        : 'Your FTP may be higher',
    message: best == null
        ? 'Your rides suggest an FTP near $near. Review zones ›'
        : 'A 5-minute best of ${best.round()} W usually goes with an FTP near $near. Review zones ›',
  );
}

/// The recovery heart rate from the stop to two minutes, against the usual drop.
RecoveryView? recoveryView(WorkoutMetrics? metrics, UsualRecovery? usual) {
  final r = metrics?.recoveryHr;
  final d60 = r?.drop60Bpm;
  final d120 = r?.drop120Bpm;
  if (r == null || d60 == null || d120 == null || d120 <= 0) return null;
  // Through (0, 0), (½, d60) and (1, d120): drop = a·t + b·t².
  final a = 4 * d60 - d120;
  final b = 2 * d120 - 4 * d60;
  final curve = [
    for (var i = 0; i <= 24; i++)
      Offset(
        i / 24,
        0.833 - 0.722 * (a * i / 24 + b * math.pow(i / 24, 2)) / d120,
      ),
  ];
  final typical = usual?.drop60Bpm;
  final diff = typical == null ? null : (d60 - typical).round();
  return RecoveryView(
    curve: curve,
    labels: ['${r.endBpm.round()}', '−${d60.round()}', '−${d120.round()}'],
    badge: diff == null ? null : '${signedWhole(diff)} vs usual',
    badgeTone: diff == null || diff >= 0 ? Tone.high : Tone.mid,
    message: typical == null
        ? 'Dropped ${d60.round()} bpm in the first minute.'
        : diff! >= 0
        ? 'Dropped ${d60.round()} bpm in the first minute; your usual is ${typical.round()}. A faster drop than '
              'usual is a sign of good fitness and recovery.'
        : 'Dropped ${d60.round()} bpm in the first minute; your usual is ${typical.round()}. A slower drop than '
              'usual can follow fatigue, heat or a hard finish.',
  );
}

// --- Rows ----------------------------------------------------------------------------------------------------------

String _effectWord(double te) => te < 1
    ? 'no benefit'
    : te < 2
    ? 'minor'
    : te < 3
    ? 'maintaining'
    : te < 4
    ? 'improving'
    : te < 5
    ? 'highly improving'
    : 'overreaching';

String _two(double v) => v.toStringAsFixed(2);

/// The performance rows: Garmin's training effect, then the run's or ride's own metrics.
List<FigureRow> performanceRows(WorkoutDetail detail, {required bool run}) {
  final m = detail.metrics;
  final rec = detail.recorded;
  final rows = <FigureRow>[];
  if (rec?.trainingEffectAerobic case final te?) {
    rows.add(
      FigureRow(
        'Training effect',
        oneDecimal(te),
        note: 'Aerobic · ${_effectWord(te)}',
        tone: te >= 2 ? FigureTone.strain : null,
      ),
    );
  }
  if (rec?.trainingEffectAnaerobic case final te?) {
    rows.add(
      FigureRow(
        'Anaerobic effect',
        oneDecimal(te),
        note: te >= 2
            ? 'Hard efforts above threshold'
            : 'Little high-intensity work',
        tone: te >= 2 ? FigureTone.strain : null,
      ),
    );
  }
  if (run) {
    if (m?.aerobicDecouplingPct case final d?) {
      rows.add(
        FigureRow(
          'Aerobic decoupling',
          '${oneDecimal(d)}%',
          note: 'Pace:HR, first vs second half. Under 5% means good endurance',
          tone: d < 5 ? FigureTone.good : FigureTone.mid,
        ),
      );
    }
    if (detail.trimp.value case final t?) {
      rows.add(
        FigureRow('TRIMP', '${t.round()}', note: 'Heart-rate training load'),
      );
    }
    if (rec?.performanceCondition case final pc?) {
      rows.add(
        FigureRow(
          'Performance condition',
          signedWhole(pc.first),
          note: 'Garmin, at ${(pc.firstAtS / 60).round()} min',
          tone: pc.first.round() > 0
              ? FigureTone.good
              : pc.first.round() < 0
              ? FigureTone.low
              : null,
        ),
      );
    }
    final avg = m?.avgPowerW;
    final np = m?.normalizedPowerW;
    if (avg != null) {
      rows.add(
        FigureRow(
          'Running power',
          np == null ? '${avg.round()} W' : '${avg.round()} · ${np.round()} W',
          note: np == null ? 'avg' : 'avg · normalised',
        ),
      );
    }
    return rows;
  }
  if (m?.variabilityIndex case final vi?) {
    rows.add(
      FigureRow(
        'Variability index',
        _two(vi),
        note: vi > 1.1
            ? 'NP ÷ average power; intervals run high'
            : 'NP ÷ average power; a steady ride',
      ),
    );
  }
  if (m?.efficiencyFactor case final ef?) {
    rows.add(
      FigureRow(
        'Efficiency factor',
        _two(ef),
        note: m?.normalizedPowerW == null
            ? 'Speed ÷ average HR'
            : 'NP ÷ average HR',
      ),
    );
  }
  if (m?.powerHrDecouplingPct case final d?) {
    rows.add(
      FigureRow(
        'Power:HR decoupling',
        '${oneDecimal(d)}%',
        note: 'First vs second half',
        tone: d < 5 ? FigureTone.good : FigureTone.mid,
      ),
    );
  }
  if (_workKj(detail) case final kj?) {
    rows.add(FigureRow('Work', '${kj.round()} kJ', note: 'Mechanical energy'));
  }
  if (detail.trimp.value case final t?) {
    rows.add(
      FigureRow('TRIMP', '${t.round()}', note: 'Heart-rate training load'),
    );
  }
  if (rec?.avgCadence case final c?) {
    final work = [
      for (final l in m?.laps ?? const <WorkoutLap>[])
        if (l.intensity == 'active') ?l.avgCadence,
    ];
    rows.add(
      FigureRow(
        'Cadence',
        work.isEmpty
            ? '${c.round()} rpm'
            : '${c.round()} · ${(work.reduce((a, b) => a + b) / work.length).round()} rpm',
        note: work.isEmpty ? 'avg' : 'avg · in intervals',
      ),
    );
  }
  return rows;
}

/// The ride's mechanical work: its average power over the timer time.
double? _workKj(WorkoutDetail detail) {
  final m = detail.metrics;
  final avg = m?.avgPowerW;
  if (m == null || avg == null) return null;
  return avg * m.durationS / 1000;
}

/// The running dynamics the watch or a sensor recorded.
List<EnduranceTile> dynamicsTiles(WorkoutRecorded? rec) {
  final d = rec?.runningDynamics;
  if (d == null) return const [];
  return [
    if (d.stepLengthMm case final v?)
      EnduranceTile('${_two(v / 1000)} m', 'Stride length'),
    if (d.stanceTimeMs case final v?)
      EnduranceTile('${v.round()} ms', 'Ground contact'),
    if (d.stanceTimeBalancePct case final v?)
      EnduranceTile('${oneDecimal(v)}%', 'GCT balance left'),
    if (d.verticalOscillationMm case final v?)
      EnduranceTile('${oneDecimal(v / 10)} cm', 'Vert. oscillation'),
    if (d.verticalRatioPct case final v?)
      EnduranceTile('${oneDecimal(v)}%', 'Vertical ratio'),
    if (rec?.avgCadence case final v?)
      EnduranceTile('${v.round()}', 'Cadence spm'),
  ];
}

/// What the workout did: the readiness each muscle lost, its strain on its day, its energy and fuel.
EffectView? effectView(WorkoutDetail detail, {required bool run}) {
  final hits = detail.muscleLoad.muscles;
  final strain = detail.strain;
  final fuel = detail.fuel;
  final energy = detail.workout.energyKcal;
  final rows = <FigureRow>[
    if (strain != null)
      FigureRow(
        'Strain',
        '+${oneDecimal(strain.added)}',
        note:
            'Added to ${_weekdays[DateTime.parse(strain.localDate).weekday - 1]}',
        tone: FigureTone.strain,
      ),
  ];
  final carbs = fuel.carbohydrateG;
  final fat = fuel.fatG;
  final kj = run ? null : _workKj(detail);
  if (energy != null) {
    rows.add(
      FigureRow(
        'Energy',
        kj != null
            ? '≈ ${thousands((energy / 10).round() * 10)} kcal'
            : '${thousands(energy)} kcal',
        note: kj != null
            ? '${kj.round()} kJ at ~24% efficiency'
            : carbs != null && fat != null
            ? '≈ ${carbs.round()} g carbs, ${fat.round()} g fat'
            : null,
      ),
    );
  }
  if (!run && carbs != null) {
    rows.add(
      FigureRow(
        'Carbs used',
        '≈ ${carbs.round()} g',
        note: 'Estimated; mostly from glycogen',
        tone: FigureTone.mid,
      ),
    );
  }
  if (run) {
    if (fuel.glycogenAfterPct case final g?) {
      rows.add(
        FigureRow(
          'Glycogen after',
          '${g.round()}%',
          note: 'Estimated',
          tone: g < 40
              ? FigureTone.low
              : g < 70
              ? FigureTone.mid
              : FigureTone.good,
        ),
      );
    }
    if (fuel.fluidL case final l?) {
      final t = fuel.temperatureC;
      rows.add(
        FigureRow(
          'Fluid loss',
          '≈ ${oneDecimal(l)} L',
          note: t == null
              ? 'Estimated at 20 °C'
              : 'Estimated at ${t.round()} °C',
        ),
      );
    }
  }
  if (hits.isEmpty && rows.isEmpty) return null;
  final descent = detail.recorded?.descentM;
  return EffectView(
    muscles: [
      for (final h in hits.take(6))
        (
          name: muscleName(h.muscle),
          drop: '−${h.drop.round()}%',
          heavy: h.drop >= 10,
        ),
    ],
    note: hits.isEmpty
        ? null
        : run
        ? descent != null && descent >= 50
              ? 'Muscle readiness drops from running too: ${descent.round()} m of descent loads the quads. Counted in '
                    'Train.'
              : 'Muscle readiness drops from running too. Counted in Train.'
        : 'Cycling is almost all concentric, so it costs the legs much less than running the same strain.',
    rows: rows,
  );
}

// --- The workout ---------------------------------------------------------------------------------------------------

/// The run or ride detail screen's content.
EnduranceView enduranceView(WorkoutInputs inputs) {
  final detail = inputs.detail;
  final w = detail.workout;
  final run = workoutKind(w) == WorkoutKind.run;
  final metrics = detail.metrics;
  final set = inputs.streams?.streams;
  final unit = detail.distanceUnit;
  final zones = inputs.zones;
  final indoor = isIndoor(w);
  final hrZones = _bounds(metrics, zones, run ? _runHr : _rideHr);
  final pwZones = _bounds(metrics, zones, _power);
  final map = enduranceMap(inputs.streams?.route, unit, run: run);
  final ftp = zones?.kinds
      .where((k) => _power(k.kind))
      .firstOrNull
      ?.thresholds
      .ftpW
      ?.value;
  final power = run || set == null
      ? null
      : powerChart(set, pwZones, ftp, indoor: map == null);
  final ownStrain = inputs.activity?.strain ?? detail.strain?.strain;
  final strainTile = ownStrain == null
      ? null
      : EnduranceTile(oneDecimal(ownStrain), 'strain', strain: true);
  final duration = metrics?.durationS ?? w.durationS.round();
  final distance = w.distanceM;
  final per = unit == DistanceUnit.mi ? 1609.344 : 1000.0;
  final unitName = unit == DistanceUnit.mi ? 'mi' : 'km';
  final avgHr = w.avgHrBpm;
  final hrTile = avgHr == null
      ? null
      : EnduranceTile(
          '${avgHr.round()}',
          'avg HR',
          zone: zoneOf(avgHr, hrZones),
        );
  final ascent = detail.recorded?.ascentM;
  final avgPower = metrics?.avgPowerW ?? w.avgPowerW;
  final np = metrics?.normalizedPowerW;
  final tiles = <EnduranceTile>[
    if (run) ...[
      if (distance != null) EnduranceTile(_two(distance / per), unitName),
      EnduranceTile(stopwatch(duration), 'time'),
      if (distance != null && distance > 0)
        EnduranceTile(
          paceClock((metrics?.movingS ?? duration) / distance * per),
          'avg /$unitName',
        ),
      ?hrTile,
      ?strainTile,
      if (ascent != null) EnduranceTile('+${ascent.round()}', 'm elevation'),
    ] else if (avgPower != null) ...[
      EnduranceTile(stopwatch(duration), 'time'),
      EnduranceTile('${avgPower.round()} W', 'avg power'),
      if (np != null)
        EnduranceTile(
          '${np.round()} W',
          'normalised',
          zone: zoneOf(np, pwZones),
        ),
      if (metrics?.intensityFactor case final f?)
        EnduranceTile(_two(f), 'intensity factor'),
      if (inputs.activity?.tss ?? detail.strain?.tss case final tss?)
        EnduranceTile('${tss.round()}', 'TSS'),
      ?strainTile,
    ] else ...[
      if (distance != null && distance > 0)
        EnduranceTile((distance / per).toStringAsFixed(1), unitName),
      EnduranceTile(stopwatch(duration), 'time'),
      ?hrTile,
      if (ascent != null && map != null)
        EnduranceTile('+${ascent.round()}', 'm elevation'),
      ?strainTile,
    ],
  ];
  final charts = <SeriesChartView>[
    if (set != null && power == null) ...[
      ?heartRateSeries(set, hrZones, w),
      if (run) ?paceSeries(set, detail),
      if (!indoor) ?elevationSeries(set, detail),
      if (run) ?cadenceSeries(set, detail, run: true),
    ],
  ];
  final meta = [
    workoutMeta(w),
    if (indoor && !run)
      typeWords(w.typeKey)
    else if (detail.fuel.temperatureC case final t?)
      '${t.round()} °C',
  ].join(' · ');
  return EnduranceView(
    title: (w.name?.trim().isNotEmpty ?? false)
        ? w.name!.trim()
        : (run ? 'Run' : 'Ride'),
    sources: sourcesLine(w.sources),
    meta: meta,
    map: map,
    power: power,
    tiles: tiles,
    charts: charts,
    zones: [
      if (!run) ?powerZones(metrics, zones),
      ?heartRateZones(metrics, zones, run: run),
      if (run) ?paceZones(metrics, zones, unit),
    ],
    intervals: run ? null : intervals(metrics, pwZones),
    splits: run ? runSplits(metrics, unit, hrZones) : null,
    powerCurve: run ? null : powerCurve(metrics),
    thresholdHint: run ? null : ftpHint(zones, w),
    recovery: recoveryView(metrics, detail.usualRecovery),
    performance: performanceRows(detail, run: run),
    dynamics: run ? dynamicsTiles(detail.recorded) : const [],
    effect: effectView(detail, run: run),
  );
}
