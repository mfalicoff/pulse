/// A workout's detail from `pulse-api`'s answers, worded for the workout screens. The server computes every metric
/// and score; this only words, places and orders what it sent.
library;

import 'dart:math' as math;
import 'dart:ui' show Offset;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../routines/muscles.dart';
import '../routines/routines_data.dart';
import '../scores/score_data.dart'
    show clockTime, localTime, oneDecimal, thousands;
import '../settings/preferences.dart' show unitSettingsProvider;
import '../time_zone.dart';
import '../train/train_data.dart' show isoDate, sourceName;
import 'endurance_data.dart';
import 'workout_view.dart';

/// Which screen a workout gets.
enum WorkoutKind { strength, walk, swim, run, ride, other }

/// The screen for [workout]: walks and hikes by their type, else by sport. Runs and rides get the endurance screen
/// (`EnduranceView`).
WorkoutKind workoutKind(Workout workout) {
  final type = workout.typeKey.toLowerCase();
  if (type.contains('walk') || type.contains('hik')) return WorkoutKind.walk;
  return switch (workout.sport) {
    'strength' => WorkoutKind.strength,
    'swim' => WorkoutKind.swim,
    'run' => WorkoutKind.run,
    'bike' => WorkoutKind.ride,
    _ => WorkoutKind.other,
  };
}

// --- Words ---------------------------------------------------------------------------------------------------------

const _weekdays = [
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
  'Sunday',
];
const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// A stopwatch time: "52:04", "1:34:12".
String stopwatch(num seconds) {
  final s = seconds.round();
  final h = s ~/ 3600;
  final m = (s % 3600) ~/ 60;
  final x = (s % 60).toString().padLeft(2, '0');
  return h > 0 ? '$h:${m.toString().padLeft(2, '0')}:$x' : '$m:$x';
}

/// A pace in minutes and seconds: "14:21", "2:04".
String paceClock(num seconds) {
  final s = seconds.round();
  return '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';
}

/// A workout's length as its tile shows it: ("3:42", "hours") from an hour on, else ("52:04", "duration").
StatTile durationTile(num seconds) {
  if (seconds >= 3600) {
    final minutes = (seconds / 60).round();
    return StatTile(
      '${minutes ~/ 60}:${(minutes % 60).toString().padLeft(2, '0')}',
      'hours',
    );
  }
  return StatTile(stopwatch(seconds), 'duration');
}

/// The workout's day and time where it was done: "Friday 18 Dec · 6:10–7:02 pm", or with [range] false
/// "Sunday 13 Dec · 9:12 am".
String workoutMeta(Workout w, {bool range = false}) {
  final start = localTime(w.startAt, w.utcOffsetMin);
  final day =
      '${_weekdays[start.weekday - 1]} ${start.day} ${_months[start.month - 1]}';
  final from = clockTime(start.hour, start.minute);
  if (!range) return '$day · $from';
  final end = start.add(Duration(seconds: w.durationS.round()));
  final to = clockTime(end.hour, end.minute);
  final sameHalf = (start.hour < 12) == (end.hour < 12);
  return sameHalf
      ? '$day · ${from.substring(0, from.length - 3)}–$to'
      : '$day · $from–$to';
}

String _capitalised(String s) =>
    s.isEmpty ? s : s[0].toUpperCase() + s.substring(1);

/// A type key in words: "indoor_climbing" is "Indoor climbing".
String typeWords(String typeKey) {
  final words = typeKey.replaceAll('_', ' ').trim();
  return words.isEmpty ? 'Workout' : _capitalised(words);
}

/// The workout's title: its name, else what it was.
String workoutTitle(Workout w, WorkoutKind kind, {bool openWater = false}) {
  final name = w.name?.trim();
  if (name != null && name.isNotEmpty) return name;
  final type = w.typeKey.toLowerCase();
  return switch (kind) {
    WorkoutKind.strength => 'Strength training',
    WorkoutKind.walk => type.contains('hik') ? 'Hike' : 'Walk',
    WorkoutKind.swim => openWater ? 'Open water swim' : 'Pool swim',
    WorkoutKind.run => 'Run',
    WorkoutKind.ride => 'Ride',
    WorkoutKind.other => typeWords(w.typeKey),
  };
}

/// "Garmin · MacroFactor".
String sourcesLine(List<String> sources) =>
    {for (final s in sources) sourceName(s)}.join(' · ');

const _hrZoneNames = ['recovery', 'aerobic', 'tempo', 'threshold', 'VO2max'];

// --- Charts --------------------------------------------------------------------------------------------------------

/// [stream]'s samples as the chart's stretches, x the share of [duration] and y [value] of the sample. A gap longer
/// than two samples splits the line.
List<List<Offset>> stretches(
  WorkoutStream stream,
  int duration,
  int interval, [
  double Function(double)? value,
]) {
  final out = <List<Offset>>[];
  var current = <Offset>[];
  int? last;
  for (var i = 0; i < stream.timeS.length && i < stream.values.length; i++) {
    final t = stream.timeS[i];
    if (last != null && t - last > 2 * interval && current.isNotEmpty) {
      out.add(current);
      current = [];
    }
    final v = stream.values[i];
    current.add(
      Offset(duration <= 0 ? 0 : t / duration, value == null ? v : value(v)),
    );
    last = t;
  }
  if (current.isNotEmpty) out.add(current);
  return out;
}

/// The plot's range around [low]–[high] on a grid of [step], and the two ticks a quarter in from each end, rounded
/// to it.
({double min, double max, List<double> ticks}) chartScale(
  double low,
  double high,
  double step,
) {
  final min = ((low - step / 2) / step).floor() * step;
  var max = ((high + step / 2) / step).ceil() * step;
  if (max - min < 2 * step) max = min + 2 * step;
  final inner = <double>[
    for (var v = min + step; v < max - step / 2; v += step) v,
  ];
  final ticks = inner.length <= 2 ? inner : [inner.first, inner.last];
  return (min: min.toDouble(), max: max.toDouble(), ticks: ticks);
}

({double low, double high})? _extent(List<List<Offset>> lines) {
  double? low;
  double? high;
  for (final s in lines) {
    for (final p in s) {
      low = low == null ? p.dy : math.min(low, p.dy);
      high = high == null ? p.dy : math.max(high, p.dy);
    }
  }
  return low == null ? null : (low: low, high: high!);
}

/// The heart rate chart, with "avg 118 · max 152 bpm".
ChartBlock? heartRateBlock(WorkoutStreamSet? set, Workout w) {
  final hr = set?.heartRateBpm;
  if (set == null || hr == null || hr.values.isEmpty) return null;
  final lines = stretches(hr, set.durationS, set.intervalS);
  final e = _extent(lines)!;
  final scale = chartScale(e.low, e.high, 20);
  return ChartBlock(
    title: 'Heart rate',
    note: heartRateSummary(w),
    chart: ChartView(
      min: scale.min,
      max: scale.max,
      ticks: [
        for (final t in scale.ticks) (value: t, label: t.round().toString()),
      ],
      start: '0:00',
      end: stopwatch(set.durationS),
      lines: lines,
    ),
  );
}

/// "avg 118 · max 152 bpm", or null without heart rate.
String? heartRateSummary(Workout w) {
  final avg = w.avgHrBpm;
  if (avg == null) return null;
  final max = w.maxHrBpm;
  return max == null
      ? 'avg ${avg.round()} bpm'
      : 'avg ${avg.round()} · max ${max.round()} bpm';
}

/// "12.4 km", "860 m" under a kilometre, "7.7 mi" in miles.
String distanceWords(double metres, DistanceUnit unit) {
  if (unit == DistanceUnit.mi) {
    return '${(metres / 1609.344).toStringAsFixed(1)} mi';
  }
  return metres < 1000
      ? '${metres.round()} m'
      : '${(metres / 1000).toStringAsFixed(1)} km';
}

/// The elevation chart of a walk or hike, with "+640 m · −640 m".
ChartBlock? elevationBlock(WorkoutStreamSet? set, WorkoutDetail detail) {
  final alt = set?.altitudeM;
  if (set == null || alt == null || alt.values.length < 2) return null;
  final lines = stretches(alt, set.durationS, set.intervalS);
  final e = _extent(lines)!;
  final step = e.high - e.low > 600
      ? 200.0
      : e.high - e.low > 150
      ? 100.0
      : 20.0;
  final scale = chartScale(e.low, e.high, step);
  final up = detail.recorded?.ascentM;
  final down = detail.recorded?.descentM;
  final distance = detail.workout.distanceM;
  return ChartBlock(
    title: 'Elevation',
    note: up == null || down == null
        ? null
        : '+${up.round()} m · −${down.round()} m',
    chart: ChartView(
      min: scale.min,
      max: scale.max,
      ticks: [for (final t in scale.ticks) (value: t, label: '${t.round()} m')],
      start: distance == null ? '0:00' : '0 ${detail.distanceUnit.value}',
      end: distance == null
          ? stopwatch(set.durationS)
          : distanceWords(distance, detail.distanceUnit),
      lines: lines,
      height: 100,
      area: true,
      strain: false,
    ),
  );
}

/// A swim's pace chart per 100 m, faster higher, with "avg 2:04 · best 1:52 /100 m".
ChartBlock? swimPaceBlock(WorkoutStreamSet? set, WorkoutDetail detail) {
  final speed = set?.speedMps;
  if (set == null || speed == null) return null;
  final paced = WorkoutStream(
    timeS: [
      for (var i = 0; i < speed.timeS.length; i++)
        if (speed.values[i] >= 0.2) speed.timeS[i],
    ],
    values: [
      for (final v in speed.values)
        if (v >= 0.2) 100 / v,
    ],
  );
  if (paced.values.length < 2) return null;
  final lines = stretches(paced, set.durationS, set.intervalS, (v) => -v);
  final e = _extent(lines)!;
  final scale = chartScale(e.low, e.high, 15);
  final best = -e.high;
  final w = detail.workout;
  final moving = detail.metrics?.movingS ?? w.durationS.round();
  final distance = w.distanceM;
  final avg = distance == null || distance <= 0
      ? null
      : moving / distance * 100;
  return ChartBlock(
    title: 'Pace',
    note: [
      if (avg != null) 'avg ${paceClock(avg)}',
      'best ${paceClock(best)} /100 m',
    ].join(' · '),
    chart: ChartView(
      min: scale.min,
      max: scale.max,
      ticks: [for (final t in scale.ticks) (value: t, label: paceClock(-t))],
      start: '0 m',
      end: distance == null
          ? stopwatch(set.durationS)
          : '${thousands(distance)} m',
      lines: lines,
    ),
  );
}

// --- Zones ---------------------------------------------------------------------------------------------------------

bool _isHeartRate(ZoneKind kind) =>
    kind == ZoneKind.heartRateRunning ||
    kind == ZoneKind.heartRateCycling ||
    kind == ZoneKind.heartRateOther;

/// The time in heart rate zones (or, for [swim], swim pace zones), with the link to the zones naming the threshold.
ZonesBlock? zonesBlock(
  WorkoutMetrics? metrics,
  Zones? zones, {
  bool swim = false,
}) {
  final counted = metrics?.timeInZones
      .where((t) => swim ? t.kind == ZoneKind.swimPace : _isHeartRate(t.kind))
      .firstOrNull;
  if (counted == null || counted.zones.isEmpty) return null;
  final total = counted.zones.fold(0, (sum, z) => sum + z.seconds);
  final kind = zones?.kinds.where((k) => k.kind == counted.kind).firstOrNull;
  final n = counted.zones.length;
  String range(ZoneTime z, int i) {
    if (swim) {
      return switch ((z.low, z.high)) {
        (final low?, final high?) => '${paceClock(low)}–${paceClock(high)}',
        (final low?, null) => 'slower than ${paceClock(low)}',
        (null, final high?) => 'faster than ${paceClock(high)}',
        (null, null) => '',
      };
    }
    final name = i < _hrZoneNames.length ? ' · ${_hrZoneNames[i]}' : '';
    final bounds = switch ((z.low, z.high)) {
      (_, final high?) when i == 0 => '< ${high + 1} bpm',
      (final low?, _) when i == n - 1 => '$low+',
      (final low?, final high?) => '$low–$high',
      (final low?, null) => '$low+',
      (null, final high?) => '< ${high + 1} bpm',
      (null, null) => '',
    };
    return '$bounds$name';
  }

  final css = kind?.thresholds.cssSPer100m?.value;
  final lthr = kind?.thresholds.lthrBpm?.value;
  return ZonesBlock(
    title: swim ? 'Pace zones' : 'Heart rate zones',
    link: swim
        ? css == null
              ? 'Zones ›'
              : 'CSS ${paceClock(css)} /100 m ›'
        : lthr == null
        ? 'Zones ›'
        : 'threshold $lthr bpm ›',
    rows: [
      for (final (i, z) in counted.zones.indexed)
        ZoneRowView(
          number: z.number,
          range: range(z, i),
          time: stopwatch(z.seconds),
          percent: total == 0 ? 0 : (z.seconds / total * 100).round(),
        ),
    ],
  );
}

// --- Strength ------------------------------------------------------------------------------------------------------

Tone toneOf(MuscleBand band) => switch (band) {
  MuscleBand.ready => Tone.high,
  MuscleBand.trainable || MuscleBand.recovering => Tone.mid,
  MuscleBand.rest => Tone.low,
};

String _number(double v) =>
    v == v.roundToDouble() ? v.round().toString() : v.toStringAsFixed(1);

/// "+20 kg · 6, 6, 5, 5 · RIR 1–2": the weights, reps and reps in reserve of one exercise's working sets.
String loggedDetail(List<StrengthLoggedSet> sets) {
  final weights = {for (final s in sets) ?s.weightKg};
  final reps = [
    for (final s in sets)
      if (s.reps case final r?) _number(r),
  ];
  final rir = [for (final s in sets) ?s.rir];
  final weight = switch (weights.length) {
    0 => null,
    1 => '${_number(weights.single)} kg',
    _ =>
      '${_number(weights.reduce(math.min))}–${_number(weights.reduce(math.max))} kg',
  };
  final rirText = rir.isEmpty
      ? null
      : rir.reduce(math.min) == rir.reduce(math.max)
      ? 'RIR ${_number(rir.first)}'
      : 'RIR ${_number(rir.reduce(math.min))}–${_number(rir.reduce(math.max))}';
  return [?weight, if (reps.isNotEmpty) reps.join(', '), ?rirText].join(' · ');
}

/// The strength session's routine, sets and muscle load, from the session, the exercise catalogue (for the muscles
/// each exercise works) and the train day (for readiness now). The five muscles with the most hard sets.
StrengthView strengthView(
  StrengthSession session,
  List<Exercise> exercises,
  TrainDay? train,
) {
  final routine = session.routine;
  final logged = session.logged;
  final template = session.template;
  final imported = logged != null && logged.sets.isNotEmpty;
  final byId = {for (final e in exercises) e.id: e};
  List<MuscleLoad> musclesOf(String? id) =>
      id == null ? const [] : byId[id]?.muscles ?? const [];

  final rows = <ExerciseSetsView>[];
  final load = <SetsOnMuscles>[];
  String? setsNote;
  if (imported) {
    final working = [
      for (final s in logged.sets)
        if (!s.warmup) s,
    ];
    final order = <String>[];
    final grouped = <String, List<StrengthLoggedSet>>{};
    for (final s in working) {
      if (!grouped.containsKey(s.exercise)) order.add(s.exercise);
      (grouped[s.exercise] ??= []).add(s);
    }
    for (final name in order) {
      final sets = grouped[name]!;
      rows.add(
        ExerciseSetsView(
          name,
          loggedDetail(sets),
          sets.length == 1 ? '1 set' : '${sets.length} sets',
        ),
      );
      load.add((sets: sets.length, muscles: musclesOf(sets.first.exerciseId)));
    }
    setsNote = 'Real sets replace the template, so muscle load and strength trends are exact.';
  } else if (template != null) {
    for (final e in template.exercises) {
      rows.add(
        ExerciseSetsView(
          e.name,
          'Template · RIR assumed ${_number(e.rir)}',
          setsAndReps(e.templateSets, e.repsMin, e.repsMax),
        ),
      );
    }
    final minutes = (session.durationS / 60).round();
    final share = (template.scale * 100).round();
    setsNote = template.scaled
        ? '$minutes min against your usual ${(minutes / template.scale).round()} min, so sets count at $share%. '
              'Import your Workout Log to make them exact.'
        : 'Each template set counts as a hard set. Import your Workout Log to make them exact.';
  }

  // Hard sets per muscle: the template's scaled sets, or one for each real working set, by the muscle's weight.
  final hard = <Muscle, double>{};
  if (imported) {
    for (final e in load) {
      for (final m in e.muscles) {
        hard[m.muscle] = (hard[m.muscle] ?? 0) + e.sets * m.weight;
      }
    }
  } else if (template != null) {
    for (final e in template.exercises) {
      for (final m in musclesOf(e.exerciseId)) {
        hard[m.muscle] = (hard[m.muscle] ?? 0) + e.sets * m.weight;
      }
    }
  }
  final readiness = {
    for (final m in train?.muscles ?? const <MuscleReadinessEntry>[])
      m.muscle: m,
  };
  final ranked = hard.entries.where((e) => e.value > 0).toList()
    ..sort((a, b) => b.value.compareTo(a.value));
  final muscles = [
    for (final e in ranked.take(5))
      if (readiness[e.key] case final r?)
        MuscleLoadView(
          name: muscleName(e.key),
          readiness: r.readiness.round(),
          tone: toneOf(r.band),
          sets: e.value.toStringAsFixed(1),
          low: imported ? null : r.range?.low.round(),
          high: imported ? null : r.range?.high.round(),
        ),
  ];

  final source = session.sources
      .where((s) => s != 'garmin')
      .map(sourceName)
      .firstOrNull;
  return StrengthView(
    sessionId: session.id,
    routine: routine?.name,
    linkNote: routine == null
        ? null
        : imported
        ? 'Sets from your Workout Log import'
        : switch (routine.linkedBy) {
            StrengthSessionRoutineLinkedBy.title =>
              'Linked by the session title',
            StrengthSessionRoutineLinkedBy.user => 'Picked by you',
          },
    pickNote:
        '${source ?? 'Your watch'} sent the session without its sets. Pick the routine so its sets count toward '
        'muscle readiness.',
    imported: imported,
    exercises: rows,
    setsNote: setsNote,
    muscles: muscles,
    musclesNote: imported
        ? 'Hard sets weighted by how much each exercise works the muscle.'
        : 'Shaded range: set counts come from the template, not what you lifted.',
  );
}

/// The hard sets and the volume in kg of [session]: the template's scaled sets, or the real working sets.
({double? sets, double? volume}) strengthTotals(StrengthSession? session) {
  if (session == null) return (sets: null, volume: null);
  final logged = session.logged;
  if (logged != null && logged.sets.isNotEmpty) {
    final working = [
      for (final s in logged.sets)
        if (!s.warmup) s,
    ];
    final volume = working.fold<double>(
      0,
      (sum, s) => sum + (s.weightKg ?? 0) * (s.reps ?? 0),
    );
    return (
      sets: working.length.toDouble(),
      volume: volume > 0 ? volume : null,
    );
  }
  final template = session.template;
  if (template == null) return (sets: null, volume: null);
  return (
    sets: template.exercises.fold<double>(0, (sum, e) => sum + e.templateSets),
    volume: null,
  );
}

// --- Splits and the route ------------------------------------------------------------------------------------------

/// The splits a few at a time, so a long walk fits in about seven rows: "per 2 km". A last stretch under half a
/// group joins the one before.
SplitsView? splitsView(WorkoutMetrics? metrics, DistanceUnit unit) {
  final splits = metrics?.splits ?? const <WorkoutSplit>[];
  if (splits.length < 2) return null;
  final group = (splits.length / 7).ceil();
  final groups = <List<WorkoutSplit>>[
    for (var i = 0; i < splits.length; i += group)
      splits.sublist(i, math.min(i + group, splits.length)),
  ];
  final per = metrics!.splitM;
  if (groups.length > 1) {
    final last = groups.last.fold<double>(0, (s, x) => s + x.distanceM);
    if (last < group * per / 2) {
      final tail = groups.removeLast();
      groups.last = [...groups.last, ...tail];
    }
  }
  final unitName = unit == DistanceUnit.mi ? 'mi' : 'km';
  String at(double metres) {
    final v = metres / per;
    return (v - v.round()).abs() < 0.05 ? '${v.round()}' : v.toStringAsFixed(1);
  }

  var covered = 0.0;
  final rows = <({String range, double pace, String elev, String hr})>[];
  for (final g in groups) {
    final distance = g.fold<double>(0, (s, x) => s + x.distanceM);
    final time = g.fold<double>(0, (s, x) => s + x.timeS);
    final climb = g.fold<double>(
      0,
      (s, x) => s + (x.ascentM ?? 0) - (x.descentM ?? 0),
    );
    final hrTime = g
        .where((x) => x.avgHrBpm != null)
        .fold<double>(0, (s, x) => s + x.timeS);
    final hr = hrTime == 0
        ? null
        : g
                  .where((x) => x.avgHrBpm != null)
                  .fold<double>(0, (s, x) => s + x.avgHrBpm! * x.timeS) /
              hrTime;
    final from = covered;
    covered += distance;
    rows.add((
      range: '${at(from)}–${at(covered)}',
      pace: distance <= 0 ? 0 : time / distance * per,
      elev: climb.round() == 0
          ? '0'
          : climb > 0
          ? '+${climb.round()}'
          : '−${(-climb).round()}',
      hr: hr == null ? '—' : hr.round().toString(),
    ));
  }
  final slowest = rows.fold<double>(0, (m, r) => math.max(m, r.pace));
  return SplitsView(
    note: group == 1 ? 'per $unitName' : 'per $group $unitName',
    unit: unitName.toUpperCase(),
    rows: [
      for (final r in rows)
        SplitRowView(
          range: r.range,
          pace: paceClock(r.pace),
          share: slowest == 0 ? 0 : r.pace / slowest,
          elevation: r.elev,
          heartRate: r.hr,
        ),
    ],
  );
}

/// The route fitted into the 358 × 220 map with 24 points to spare, north up, its shape kept.
RouteMapView? routeMap(WorkoutRoute? route) {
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
  const h = 220.0;
  const pad = 24.0;
  final spanX = maxX - minX;
  final spanY = maxY - minY;
  final scale = math.min(
    spanX == 0 ? double.infinity : (w - 2 * pad) / spanX,
    spanY == 0 ? double.infinity : (h - 2 * pad) / spanY,
  );
  final s = scale.isFinite ? scale : 0.0;
  final offX = (w - spanX * s) / 2;
  final offY = (h - spanY * s) / 2;
  return RouteMapView([
    for (var i = 0; i < points.length; i++)
      Offset((offX + (xs[i] - minX) * s) / w, (offY + (ys[i] - minY) * s) / h),
  ]);
}

// --- The workout ---------------------------------------------------------------------------------------------------

/// What the screen is built from: the server's answers about one workout.
class WorkoutInputs {
  const WorkoutInputs({
    required this.detail,
    this.streams,
    this.activity,
    this.session,
    this.exercises = const [],
    this.train,
    this.zones,
  });

  final WorkoutDetail detail;
  final WorkoutStreams? streams;

  /// The workout in its day's strain: its training stress and strain.
  final DayActivity? activity;

  /// The strength session, for a strength workout.
  final StrengthSession? session;
  final List<Exercise> exercises;

  /// Today's muscle readiness.
  final TrainDay? train;
  final Zones? zones;
}

/// Where the load came from, under it.
String? loadNote(
  DayActivity activity,
  WorkoutKind kind,
  StrengthView? strength,
  Zones? zones,
) {
  int? lthr() {
    for (final k in zones?.kinds ?? const <KindZones>[]) {
      if (_isHeartRate(k.kind) &&
          (k.kind == ZoneKind.heartRateOther ||
              (kind == WorkoutKind.walk &&
                  k.kind == ZoneKind.heartRateRunning))) {
        return k.thresholds.lthrBpm?.value;
      }
    }
    return null;
  }

  final minutes = (activity.durationS / 60).round();
  return switch (activity.tssMethod) {
    TssMethod.power => 'From power against your FTP.',
    TssMethod.pace =>
      kind == WorkoutKind.swim
          ? 'From swim pace against your critical swim speed.'
          : 'From pace against your threshold pace.',
    TssMethod.heartRate =>
      strength != null && strength.routine == null
          ? 'From heart rate only until a routine is picked.'
          : switch (lthr()) {
              final t? => 'From heart rate against your threshold, $t bpm.',
              null => 'From heart rate against your threshold.',
            },
    TssMethod.effort =>
      strength == null
          ? '$minutes min at a moderate effort.'
          : strength.imported
          ? "From your real hard sets and the session's length."
          : strength.routine == null
          ? "From the session's length at a moderate effort."
          : "From the template's hard sets and the session's length.",
  };
}

/// The workout detail screen's content.
WorkoutView workoutView(WorkoutInputs inputs) {
  final detail = inputs.detail;
  final w = detail.workout;
  final kind = workoutKind(w);
  final set = inputs.streams?.streams;
  final route = inputs.streams?.route;
  final map = kind == WorkoutKind.walk || kind == WorkoutKind.swim
      ? routeMap(route)
      : null;
  final openWater = kind == WorkoutKind.swim && map != null;
  final activity = inputs.activity;
  final unit = detail.distanceUnit;
  // What the workout did to its day, as the server scores it now.
  final effect = detail.strain;
  final ownStrain = activity?.strain ?? effect?.strain;
  final strainTile = ownStrain == null
      ? null
      : StatTile(oneDecimal(ownStrain), 'strain', strain: true);
  final avgHr = w.avgHrBpm;
  final hrTile = StatTile(avgHr == null ? '—' : '${avgHr.round()}', 'avg bpm');

  final session = kind == WorkoutKind.strength ? inputs.session : null;
  final strength = session == null
      ? null
      : strengthView(session, inputs.exercises, inputs.train);

  final stats = <StatTile>[];
  final blocks = <WorkoutBlock>[];
  SplitsView? splits;
  HeartRateNoteView? hrNote;
  CardioMusclesView? cardio;
  switch (kind) {
    case WorkoutKind.strength:
      final totals = strengthTotals(session);
      stats.addAll([
        StatTile(stopwatch(w.durationS), 'duration'),
        hrTile,
        StatTile(
          w.energyKcal == null ? '—' : '${w.energyKcal!.round()}',
          'kcal',
        ),
        StatTile(
          totals.sets == null ? '—' : _number(totals.sets!),
          'hard sets',
        ),
        StatTile(
          totals.volume == null ? '—' : thousands(totals.volume!),
          'kg volume',
        ),
        ?strainTile,
      ]);
    case WorkoutKind.walk:
      final distance = w.distanceM;
      final per = unit == DistanceUnit.mi ? 1609.344 : 1000.0;
      final moving = detail.metrics?.movingS ?? w.durationS;
      final ascent = detail.recorded?.ascentM;
      stats.addAll([
        if (distance != null)
          StatTile(
            (distance / per).toStringAsFixed(1),
            unit == DistanceUnit.mi ? 'mi' : 'km',
          ),
        durationTile(w.durationS),
        if (map != null && ascent != null)
          StatTile('+${ascent.round()}', 'm ascent'),
        if (distance != null && distance > 0)
          StatTile(
            paceClock(moving / distance * per),
            unit == DistanceUnit.mi ? 'avg /mi' : 'avg /km',
          ),
        hrTile,
        ?strainTile,
      ]);
      splits = map == null ? null : splitsView(detail.metrics, unit);
      final date = w.localDate;
      final legs = [
        for (final m in inputs.train?.muscles ?? const <MuscleReadinessEntry>[])
          if (m.lastTrained == date && m.lastSets == null) m,
      ]..sort((a, b) => a.readiness.compareTo(b.readiness));
      if (legs.isNotEmpty) {
        cardio = CardioMusclesView(
          rows: [
            for (final m in legs.take(4))
              (
                name: muscleName(m.muscle),
                readiness: m.readiness.round(),
                tone: toneOf(m.band),
              ),
          ],
          note: 'Readiness now.',
        );
      }
    case WorkoutKind.swim:
      final distance = w.distanceM;
      final moving = detail.metrics?.movingS ?? w.durationS.round();
      final cadence = detail.recorded?.avgCadence;
      stats.addAll([
        if (distance != null) StatTile(thousands(distance), 'm'),
        StatTile(stopwatch(moving), 'moving'),
        if (distance != null && distance > 0)
          StatTile(paceClock(moving / distance * 100), 'avg /100 m'),
        if (cadence != null) StatTile('${cadence.round()}', 'strokes /min'),
        ?strainTile,
      ]);
      if (heartRateSummary(w) case final summary?) {
        hrNote = HeartRateNoteView(
          summary: summary,
          note: 'Wrist heart rate is unreliable in water, so load comes from pace against your CSS.',
        );
      }
    case WorkoutKind.run || WorkoutKind.ride || WorkoutKind.other:
      stats.addAll([durationTile(w.durationS), hrTile, ?strainTile]);
  }

  if (kind == WorkoutKind.swim) {
    if (swimPaceBlock(set, detail) case final pace?) blocks.add(pace);
    if (zonesBlock(detail.metrics, inputs.zones, swim: true) case final z?) {
      blocks.add(z);
    }
  } else {
    if (kind == WorkoutKind.walk && map != null) {
      if (elevationBlock(set, detail) case final e?) blocks.add(e);
    }
    if (heartRateBlock(set, w) case final hr?) blocks.add(hr);
    if (zonesBlock(detail.metrics, inputs.zones) case final z?) blocks.add(z);
  }

  return WorkoutView(
    title: workoutTitle(w, kind, openWater: openWater),
    sources: sourcesLine(w.sources),
    meta: workoutMeta(w, range: kind == WorkoutKind.strength),
    map: map,
    stats: stats,
    strength: strength,
    blocks: blocks,
    splits: splits,
    heartRateNote: hrNote,
    cardioMuscles: cardio,
    load: activity == null
        ? null
        : WorkoutLoadView(
            tss: '${activity.tss.round()}',
            strain: oneDecimal(effect?.added ?? activity.strain),
            note: loadNote(activity, kind, strength, inputs.zones),
          ),
    activityType: kind == WorkoutKind.other ? typeWords(w.typeKey) : null,
  );
}

/// The workout [id] opened from Strain's [date] (the workout's own day when null).
typedef WorkoutKey = ({String id, String? date});

/// A workout's detail: the workout and its streams, its strain that day, and for a strength session the session,
/// the exercises and today's readiness; a walk also reads today's readiness for the muscles it loaded. A run or a
/// ride is an `EnduranceView`, anything else a [WorkoutView]. Only the workout itself is needed: the rest is left out
/// when it fails.
final workoutProvider = FutureProvider.autoDispose
    .family<DetailView, WorkoutKey>((ref, key) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      // The phone's copy of the units, so a change shows before the server has it; the server's own without one.
      final distanceUnit = ref
          .watch(unitSettingsProvider.future)
          .then<DistanceUnit?>(
            (u) => u.toApi().distance,
            onError: (Object _) => null,
          );
      final zone = await ref.watch(timeZoneProvider).at(now);
      Future<T?> maybe<T>(Future<T> Function() f) async {
        try {
          return await f();
        } on Object {
          return null;
        }
      }

      final detail = await api.getWorkout(
        key.id,
        timeZone: zone,
        distanceUnit: await distanceUnit,
      );
      final w = detail.workout;
      final kind = workoutKind(w);
      final date = w.localDate;
      final streams = maybe(
        () => api.getWorkoutStreams(key.id, timeZone: zone),
      );
      final strain = maybe(() => api.getStrainDay(date, timeZone: zone));
      final zones = maybe(() => api.getZones(date: date));
      final train = kind == WorkoutKind.strength || kind == WorkoutKind.walk
          ? maybe(() => api.getTrainDay(isoDate(now), timeZone: zone))
          : Future.value(null);
      final sessions = kind == WorkoutKind.strength
          ? maybe(
              () => api.listStrengthSessions(
                from: date,
                to: date,
                timeZone: zone,
              ),
            )
          : Future.value(null);
      final exercises = kind == WorkoutKind.strength
          ? maybe(() => ref.watch(exercisesProvider.future))
          : Future.value(null);
      final day = await strain;
      bool same(String id) => id == key.id || id == w.id;
      final activity =
          day?.activities.where((a) => same(a.id)).firstOrNull ??
          day?.activities.where((a) => a.startAt == w.startAt).firstOrNull;
      final list = (await sessions)?.sessions ?? const <StrengthSession>[];
      final session =
          list.where((s) => same(s.id)).firstOrNull ??
          list.where((s) => s.startAt == w.startAt).firstOrNull;
      if (kind == WorkoutKind.run || kind == WorkoutKind.ride) {
        return enduranceView(
          WorkoutInputs(
            detail: detail,
            streams: await streams,
            activity: activity,
            zones: await zones,
          ),
        );
      }
      return workoutView(
        WorkoutInputs(
          detail: detail,
          streams: await streams,
          activity: activity,
          session: session,
          exercises: await exercises ?? const [],
          train: await train,
          zones: await zones,
        ),
      );
    });
