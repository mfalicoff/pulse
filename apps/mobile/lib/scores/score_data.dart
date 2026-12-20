/// What the Recovery, Strain and Sleep detail screens show, built from `pulse-api`'s day details. The server computes
/// every score and its inputs; this only words, orders and places what it sent.
library;

import 'dart:math' as math;

import 'package:flutter/painting.dart' show Offset;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../time_zone.dart';
import '../train/train_data.dart' show isoDate;
import 'score_widgets.dart';

// --- Wording ----------------------------------------------------------------------------------------------------

const _weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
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

DateTime _date(String iso) {
  final d = DateTime.parse(iso);
  return DateTime(d.year, d.month, d.day);
}

/// A duration as hours and minutes: "7:56", "0:14".
String hoursMinutes(double seconds) {
  final minutes = (seconds / 60).round();
  return '${minutes ~/ 60}:${(minutes % 60).toString().padLeft(2, '0')}';
}

/// A change in hours and minutes with its sign: "+0:06", "−0:20".
String signedHoursMinutes(double seconds) =>
    '${seconds < 0 ? '−' : '+'}${hoursMinutes(seconds.abs())}';

/// A clock time as the cards write it: "12:40 pm", "11 pm" when [compact] and on the hour.
String clockTime(int hour, int minute, {bool compact = false}) {
  final h = hour % 12 == 0 ? 12 : hour % 12;
  final suffix = hour < 12 ? 'am' : 'pm';
  if (compact && minute == 0) return '$h $suffix';
  return '$h:${minute.toString().padLeft(2, '0')} $suffix';
}

/// [at] on the clock where it happened: at [utcOffsetMin] from UTC, or in the phone's zone without one. Only the
/// fields are meaningful, not the instant.
DateTime localTime(DateTime at, int? utcOffsetMin) => utcOffsetMin == null
    ? at.toLocal()
    : at.toUtc().add(Duration(minutes: utcOffsetMin));

/// A number with one decimal: "6.8".
String oneDecimal(double value) => value.toStringAsFixed(1);

/// A signed number with a real minus sign: "+4", "−0.4".
String signed(double value, {int decimals = 0}) {
  final text = value.abs().toStringAsFixed(decimals);
  if (double.parse(text) == 0) return text;
  return '${value < 0 ? '−' : '+'}$text';
}

/// A whole number with thousands separators: "6,420".
String thousands(double value) {
  final digits = value.round().toString();
  final out = StringBuffer();
  for (var i = 0; i < digits.length; i++) {
    if (i > 0 && (digits.length - i) % 3 == 0) out.write(',');
    out.write(digits[i]);
  }
  return out.toString();
}

/// A share as a whole percentage: "94%".
String percent(double share) => '${(share * 100).round()}%';

/// A range of strain: "14–18".
String strainRange(StrainTarget target) =>
    '${_trim(target.low)}–${_trim(target.high)}';

String _trim(double v) =>
    v == v.roundToDouble() ? v.round().toString() : oneDecimal(v);

/// The weekday of each of [dates] under its bar.
List<String> _weekdayLabels(List<String> dates) => [
  for (final d in dates) _weekdays[_date(d).weekday - 1],
];

/// The x labels of a [days]-long daily series: its first day ("5 Dec"), its middle day of the month ("11") when it
/// has 14 days, and "Today" (or the last day) at the end.
List<AxisLabel> dailyLabels(
  List<String> dates,
  DateTime today, {
  bool middle = true,
}) {
  if (dates.isEmpty) return const [];
  final first = _date(dates.first);
  final last = _date(dates.last);
  final n = dates.length;
  final isToday = last == DateTime(today.year, today.month, today.day);
  return [
    (at: 0, text: '${first.day} ${_months[first.month - 1]}', align: 0),
    if (middle && n > 2)
      (
        at: ((n - 1) ~/ 2) / (n - 1),
        text: '${_date(dates[(n - 1) ~/ 2]).day}',
        align: 0.5,
      ),
    (
      at: 1,
      text: isToday ? 'Today' : '${last.day} ${_months[last.month - 1]}',
      align: 1,
    ),
  ];
}

/// Ticks [step] apart from the first multiple of it at or over [min] up to [max].
List<AxisTick> stepTicks(double min, double max, double step) => [
  for (var v = (min / step).ceil() * step; v <= max + 1e-9; v += step)
    (value: v, label: _trim(v)),
];

/// A daily series as a line chart: its values (breaking where a day has none), its normal range as the band, and a
/// scale that leaves room around them, with three ticks.
LineChartView dailyChart(
  DaySeries series,
  DateTime today, {
  bool middle = true,
}) {
  final values = [for (final d in series.days) d.value];
  final known = [...values.whereType<double>(), ?series.low, ?series.high];
  final n = values.length;
  final lines = <List<Offset>>[];
  var current = <Offset>[];
  for (final (i, v) in values.indexed) {
    if (v == null) {
      if (current.isNotEmpty) lines.add(current);
      current = <Offset>[];
    } else {
      current.add(Offset(n < 2 ? 1 : i / (n - 1), v));
    }
  }
  if (current.isNotEmpty) lines.add(current);
  if (known.isEmpty) {
    return LineChartView(
      min: 0,
      max: 1,
      ticks: const [],
      labels: dailyLabels(
        [for (final d in series.days) d.date],
        today,
        middle: middle,
      ),
      lines: lines,
    );
  }
  final low = known.reduce(math.min);
  final high = known.reduce(math.max);
  final step = _niceStep((high - low) / 2);
  final min = (low / step).floor() * step - step / 2;
  final max = (high / step).ceil() * step + step / 2;
  return LineChartView(
    min: min,
    max: max,
    ticks: stepTicks(min, max, step),
    labels: dailyLabels(
      [for (final d in series.days) d.date],
      today,
      middle: middle,
    ),
    lines: lines,
    bandLow: series.low,
    bandHigh: series.high,
  );
}

double _niceStep(double raw) {
  if (raw <= 0) return 1;
  final magnitude = math
      .pow(10, (math.log(raw) / math.ln10).floor())
      .toDouble();
  for (final m in [1, 2, 4, 5, 10]) {
    if (raw <= m * magnitude) return m * magnitude;
  }
  return 10 * magnitude;
}

// --- Recovery -------------------------------------------------------------------------------------------------

/// One input's part in the recovery score, as a row of "What made today's score".
class ComponentView {
  const ComponentView({required this.name, required this.note, this.z});

  final String name;

  /// The value and the weight, or why it didn't count.
  final String note;

  /// Standard deviations from the baseline, positive better; null when it didn't count.
  final double? z;

  /// "+0.9 SD", or a dash when it didn't count.
  String get value => switch (z) {
    final z? => '${signed(z, decimals: 1)} SD',
    null => '—',
  };
}

/// A 14-day series card: its latest value, the change badge and the chart.
class SeriesView {
  const SeriesView({
    required this.chart,
    this.value,
    this.caption,
    this.change,
    this.better = true,
  });

  final LineChartView chart;

  /// The big number over the chart ("58"), with its caption.
  final String? value;
  final String? caption;

  /// The badge: the change against the baseline ("+6%", "−2 bpm"), and whether it is for the better.
  final String? change;
  final bool better;
}

/// What a row of "Things that moved it" is about, for its icon and colour.
enum MovedKind { alcohol, meal, training }

/// How a thing moved the score.
enum MovedTone { neutral, helped, hurt }

/// A row of "Things that moved it".
class MovedView {
  const MovedView({
    required this.kind,
    required this.title,
    required this.note,
    required this.value,
    required this.unit,
    this.tone = MovedTone.neutral,
  });

  final MovedKind kind;
  final String title;
  final String note;
  final String value;
  final String unit;
  final MovedTone tone;
}

/// The Recovery detail screen's content.
class RecoveryView {
  const RecoveryView({
    required this.level,
    required this.score,
    required this.badge,
    required this.reason,
    required this.components,
    required this.week,
    this.target,
    this.baselineNote,
    this.hrv,
    this.restingHr,
    this.weekCaption,
    this.moved = const [],
    this.componentsTitle = 'What made today’s score',
    this.hrvTitle = 'HRV · 14 days',
    this.restingHrTitle = 'Resting HR · 14 days',
    this.weekTitle = 'Last 7 days',
  });

  final RecoveryLevel? level;
  final int? score;

  /// The verdict's tag: "Ready to push", or "Calibrating".
  final String badge;
  final String? reason;

  /// "Strain target today: 14–18".
  final String? target;

  final String? baselineNote;
  final List<ComponentView> components;
  final SeriesView? hrv;
  final SeriesView? restingHr;
  final List<DayBar> week;
  final String? weekCaption;
  final List<MovedView> moved;

  /// The cards' titles: the Day tab's, or the range's.
  final String componentsTitle;
  final String hrvTitle;
  final String restingHrTitle;
  final String weekTitle;
}

/// A row of "Things that moved it" from the server's [factor]: the drinks for alcohol, else how it moved the morning.
MovedView movedView(RecoveryFactor factor) {
  final kind = switch (factor.kind) {
    RecoveryFactorKind.alcohol => MovedKind.alcohol,
    RecoveryFactorKind.meal => MovedKind.meal,
    RecoveryFactorKind.training => MovedKind.training,
  };
  final tone = switch (factor.effect) {
    RecoveryFactorEffect.helped => MovedTone.helped,
    RecoveryFactorEffect.hurt => MovedTone.hurt,
    RecoveryFactorEffect.neutral => MovedTone.neutral,
  };
  final (value, unit) = switch ((factor.drinks, tone)) {
    (final drinks?, _) => ('$drinks', drinks == 1 ? 'drink' : 'drinks'),
    (null, MovedTone.helped) => ('+', 'helped'),
    (null, MovedTone.hurt) => (
      '\u2212',
      kind == MovedKind.training ? 'still felt' : 'hurt',
    ),
    (null, MovedTone.neutral) => ('·', 'noted'),
  };
  return MovedView(
    kind: kind,
    title: factor.title,
    note: factor.text,
    value: value,
    unit: unit,
    tone: tone,
  );
}

String _inputName(RecoveryInput input) => switch (input) {
  RecoveryInput.hrv => 'HRV',
  RecoveryInput.restingHr => 'Resting HR',
  RecoveryInput.sleep => 'Sleep',
  RecoveryInput.stress => 'Stress',
};

String _inputValue(RecoveryInput input, double value) => switch (input) {
  RecoveryInput.hrv => '${value.round()} ms',
  RecoveryInput.restingHr => '${value.round()} bpm',
  RecoveryInput.sleep => hoursMinutes(value),
  RecoveryInput.stress => 'day avg ${value.round()}',
};

/// The verdict's tag for [level].
String levelBadge(RecoveryLevel level) => switch (level) {
  RecoveryLevel.green => 'Ready to push',
  RecoveryLevel.yellow => 'Go lighter',
  RecoveryLevel.red => 'Recover today',
};

/// The Recovery screen's content from the server's [day], on [now].
RecoveryView recoveryView(RecoveryDay day, DateTime now) {
  final components = <ComponentView>[
    for (final (i, c) in day.components.indexed)
      ComponentView(
        name: _inputName(c.input),
        note: [
          if (c.value case final v?) _inputValue(c.input, v),
          '${(c.weight * 100).round()}%${i == 0 ? ' weight' : ''}',
        ].join(' · '),
        z: c.z,
      ),
    for (final m in day.missing)
      ComponentView(
        name: _inputName(m.input),
        note: switch (m.reason) {
          ScoreMissingReason.noData => 'no data last night',
          ScoreMissingReason.buildingBaseline => 'building a baseline',
        },
      ),
  ];
  final level = day.level;
  final target = day.strainTarget;
  final reason = switch (day.status) {
    RecoveryStatus.scored => day.reason,
    RecoveryStatus.calibrating =>
      'Recovery is scored once there are 14 nights of data to compare with.',
    RecoveryStatus.unavailable =>
      day.reason ?? 'Not enough data last night to score recovery.',
  };
  return RecoveryView(
    level: level,
    score: day.score,
    badge: switch (day.status) {
      RecoveryStatus.calibrating => 'Calibrating',
      _ when level != null => levelBadge(level),
      _ => 'No score',
    },
    reason: reason,
    target: target == null
        ? null
        : 'Strain target today: ${strainRange(target)}',
    baselineNote: components.isEmpty ? null : 'vs your 28-night baseline',
    components: components,
    hrv: _hrvView(day.hrv, now),
    restingHr: _restingHrView(day.restingHr, now),
    week: [
      for (final (i, d) in day.history.indexed)
        (
          value: d.score?.toDouble(),
          label: _weekdayLabels([for (final h in day.history) h.date])[i],
        ),
    ],
    weekCaption: day.historyNote?.text,
    moved: [
      for (final f in day.factors ?? const <RecoveryFactor>[]) movedView(f),
    ],
  );
}

double? _latest(DaySeries series) =>
    series.days.isEmpty ? null : series.days.last.value;

SeriesView? _hrvView(DaySeries series, DateTime now) {
  if (series.days.every((d) => d.value == null)) return null;
  final latest = _latest(series);
  final baseline = series.baseline;
  String? change;
  var better = true;
  if (latest != null && baseline != null && baseline > 0) {
    final share = latest / baseline - 1;
    change = '${signed(share * 100)}%';
    better = share >= 0;
  }
  return SeriesView(
    chart: dailyChart(series, now),
    value: latest?.round().toString(),
    caption: series.low == null
        ? 'ms overnight average'
        : 'ms overnight average · band = your normal range',
    change: change,
    better: better,
  );
}

SeriesView? _restingHrView(DaySeries series, DateTime now) {
  if (series.days.every((d) => d.value == null)) return null;
  final latest = _latest(series);
  final baseline = series.baseline;
  String? change;
  var better = true;
  if (latest != null && baseline != null) {
    final diff = latest - baseline;
    change = '${signed(diff)} bpm';
    better = diff.round() <= 0;
  }
  return SeriesView(
    chart: dailyChart(series, now, middle: false),
    change: change,
    better: better,
  );
}

final recoveryProvider = FutureProvider.autoDispose
    .family<RecoveryView, String?>((ref, date) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      final day = await api.getRecoveryDay(
        date ?? isoDate(now),
        timeZone: await ref.watch(timeZoneProvider).at(now),
      );
      return recoveryView(day, now);
    });

// --- Strain ---------------------------------------------------------------------------------------------------

/// What an activity row's icon shows.
enum ActivityKind { run, walk, ride, swim, strength, other, steps }

/// A row of Strain's activities.
class ActivityView {
  const ActivityView({
    required this.kind,
    required this.title,
    required this.note,
    required this.strain,
    this.id,
    this.unit,
  });

  final ActivityKind kind;
  final String title;
  final String note;

  /// The value at the right: the activity's strain, or a range's session count.
  final String? strain;

  /// The value's unit: "strain" unless given.
  final String? unit;

  /// The activity's id, to open its workout view; null for steps.
  final String? id;
}

/// Strain's training load card.
class LoadView {
  const LoadView({
    required this.fitness,
    required this.fatigue,
    required this.form,
    required this.formPositive,
    this.state,
    this.ratio,
  });

  final String fitness;
  final String fatigue;
  final String form;
  final bool formPositive;

  /// "Building", "Maintaining", "Detraining" or "Overreaching"; null while the server has none (no fitness yet).
  final String? state;

  /// The acute:chronic ratio, left out while fitness is 0.
  final double? ratio;
}

/// The Strain detail screen's content.
class StrainView {
  const StrainView({
    required this.strain,
    required this.summary,
    required this.throughDay,
    required this.activities,
    required this.zones,
    required this.load,
    required this.week,
    this.target,
    this.planned = false,
    this.zoneLabels,
    this.zonesTitle = 'Heart-rate zones today',
    this.weekTitle = 'Last 7 days',
  });

  final double strain;
  final StrainTarget? target;

  /// The sentence under the gauge.
  final String summary;

  /// Strain through the day; null for a range, which has no day to draw.
  final LineChartView? throughDay;

  /// Whether [throughDay] has the planned session's dashed projection.
  final bool planned;

  final List<ActivityView> activities;

  /// Minutes in zones 1 to 5; empty without heart rate and zones.
  final List<int> zones;

  /// Each zone's time as written beside it: "48 min" unless given ("12 h" over a range).
  final List<String>? zoneLabels;
  final LoadView load;
  final List<DayBar> week;

  /// The cards' titles: the Day tab's, or the range's.
  final String zonesTitle;
  final String weekTitle;
}

ActivityKind activityKind(DayActivity a) => kindOf(a.sport, a.typeKey);

/// What an activity of [sport] and [typeKey] shows as its icon: a walk or hike by its type, else its sport.
ActivityKind kindOf(String sport, String typeKey) {
  final type = typeKey.toLowerCase();
  if (type.contains('walk') || type.contains('hik')) return ActivityKind.walk;
  return switch (sport) {
    'run' => ActivityKind.run,
    'bike' => ActivityKind.ride,
    'swim' => ActivityKind.swim,
    'strength' => ActivityKind.strength,
    _ => ActivityKind.other,
  };
}

String _activityTitle(DayActivity a) {
  final name = a.name;
  if (name != null && name.trim().isNotEmpty) return name.trim();
  return _typeTitle(a.typeKey);
}

/// An activity type as a title: "trail_running" as "Trail running".
String _typeTitle(String typeKey) {
  final words = typeKey.replaceAll('_', ' ').trim();
  if (words.isEmpty) return 'Activity';
  return words[0].toUpperCase() + words.substring(1);
}

/// "12:40 pm · 34 min · avg HR 104".
String activityNote(DayActivity a) {
  final start = localTime(a.startAt, a.utcOffsetMin);
  final minutes = (a.durationS / 60).round();
  return [
    clockTime(start.hour, start.minute),
    minutes >= 60 ? '${minutes ~/ 60} h ${minutes % 60} min' : '$minutes min',
    if (a.avgHr case final hr?) 'avg HR ${hr.round()}',
  ].join(' · ');
}

/// The sentence under the strain gauge: the server's [note] on the target when it sends one, with a word on missing steps.
String strainSummary(
  double strain,
  StrainTarget? target, {
  required bool steps,
  String? note,
}) {
  final noSteps = steps
      ? ''
      : ' No steps today, so this is your activities alone.';
  if (note != null) return '$note$noSteps';
  if (target == null) {
    return 'Strain builds through the day from your activities and steps.$noSteps';
  }
  final value = double.parse(oneDecimal(strain));
  if (value < target.low) {
    return '${oneDecimal(target.low - value)} more to reach your target.$noSteps';
  }
  if (value <= target.high) return 'You’re in your target range.$noSteps';
  return '${oneDecimal(value - target.high)} past the top of your target.$noSteps';
}

/// Strain through the day: from 6 am (or the first point) to 10 pm (or the last), whole hours, on a 0–21 scale.
LineChartView throughDayChart(
  List<StrainPoint> points,
  StrainTarget? target,
  DateTime date,
) {
  final day = DateTime(date.year, date.month, date.day);
  double hours(DateTime at) => at.toLocal().difference(day).inMinutes / 60;
  final xs = [for (final p in points) hours(p.at)];
  final start = math
      .min(6.0, xs.isEmpty ? 6.0 : xs.reduce(math.min).floorToDouble())
      .clamp(0.0, 24.0);
  final end = math
      .max(22.0, xs.isEmpty ? 22.0 : xs.reduce(math.max).ceilToDouble())
      .clamp(start + 1, 24.0);
  double at(double h) => (h - start) / (end - start);
  return LineChartView(
    min: 0,
    max: 21,
    ticks: [
      for (final v in [0.0, 7.0, 14.0, 21.0]) (value: v, label: _trim(v)),
    ],
    labels: [
      (at: 0, text: clockTime(start.floor(), 0, compact: true), align: 0),
      for (final h in [12, 18])
        if (h > start + 2 && h < end - 2)
          (
            at: at(h.toDouble()),
            text: clockTime(h, 0, compact: true),
            align: 0.5,
          ),
      (at: 1, text: clockTime(end.floor() % 24, 0, compact: true), align: 1),
    ],
    lines: [
      if (points.isNotEmpty)
        [
          for (final (i, p) in points.indexed)
            Offset(at(xs[i]).clamp(0.0, 1.0), p.strain),
        ],
    ],
    bandLow: target?.low,
    bandHigh: target?.high,
  );
}

/// The Strain screen's content from the server's [day], on [now].
StrainView strainView(StrainDay day, DateTime now) {
  final date = _date(day.date);
  final load = day.load;
  return StrainView(
    strain: day.strain,
    target: day.target,
    summary: strainSummary(
      day.strain,
      day.target,
      steps: day.steps != null,
      note: day.targetNote?.text,
    ),
    throughDay: throughDayChart(day.throughDay, day.target, date),
    activities: [
      for (final a in day.activities)
        ActivityView(
          kind: activityKind(a),
          title: _activityTitle(a),
          note: activityNote(a),
          strain: oneDecimal(a.strain),
          id: a.id,
        ),
      if (day.steps case final steps?)
        ActivityView(
          kind: ActivityKind.steps,
          title: 'Steps and daily movement',
          note: '${thousands(steps)} steps',
          strain: switch (day.stepsStrain) {
            final strain? => oneDecimal(strain),
            null => null,
          },
        ),
    ],
    zones: day.heartRateZones.isEmpty
        ? const []
        : [
            for (var z = 1; z <= 5; z++)
              (day.heartRateZones
                          .where((s) => s.zone == z)
                          .fold(0, (sum, s) => sum + s.seconds) /
                      60)
                  .round(),
          ],
    load: LoadView(
      fitness: load.fitness.round().toString(),
      fatigue: load.fatigue.round().toString(),
      form: signed(load.form),
      formPositive: load.form.round() >= 0,
      state: switch (load.state) {
        TrainingLoadState.building => 'Building',
        TrainingLoadState.maintaining => 'Maintaining',
        TrainingLoadState.detraining => 'Detraining',
        TrainingLoadState.overreaching => 'Overreaching',
        null => null,
      },
      ratio: load.acuteChronic,
    ),
    week: [
      for (final (i, d) in day.history.indexed)
        (
          value: d.value,
          label: _weekdayLabels([for (final h in day.history) h.date])[i],
        ),
    ],
  );
}

final strainProvider = FutureProvider.autoDispose.family<StrainView, String?>((
  ref,
  date,
) async {
  final api = ref.watch(apiProvider);
  final now = ref.watch(clockProvider)();
  final day = await api.getStrainDay(
    date ?? isoDate(now),
    timeZone: await ref.watch(timeZoneProvider).at(now),
  );
  return strainView(day, now);
});

// --- Sleep ----------------------------------------------------------------------------------------------------

/// A sleep stage, in the hypnogram's rows from the top.
enum StageKind { awake, rem, light, deep }

/// One stretch of a stage, from [start] to [end] along the night (0 to 1).
typedef StageSpan = ({StageKind stage, double start, double end});

/// One stage's total under the hypnogram.
class StageTotal {
  const StageTotal(this.stage, this.label, this.duration, this.note);

  final StageKind stage;
  final String label;
  final String duration;
  final String? note;
}

/// A row of "Tonight you need".
class NeedRow {
  const NeedRow(this.title, this.note, this.value);

  final String title;
  final String? note;
  final String value;
}

/// A night's bar on the consistency chart, in hours from the midnight before it woke (negative before midnight).
typedef NightBar = ({String label, double? bed, double? wake});

/// The consistency chart: the nights, the hours it spans, its labels, and tonight's bedtime column.
class ConsistencyView {
  const ConsistencyView({
    required this.nights,
    required this.start,
    required this.end,
    required this.labels,
    this.bedBy,
  });

  final List<NightBar> nights;
  final double start;
  final double end;

  /// Each label's hour and text.
  final List<(double, String)> labels;

  /// Tonight's bedtime, as a 30-minute column.
  final double? bedBy;
}

/// A figure of the overnight card.
typedef OvernightStat = ({String value, String label});

/// The Sleep detail screen's content.
class SleepView {
  const SleepView({
    required this.score,
    required this.lines,
    required this.totals,
    this.tonight,
    this.needRows = const [],
    required this.consistency,
    required this.overnight,
    this.asleep,
    this.missing,
    this.stages = const [],
    this.stageLabels = const [],
    this.bedBy,
    this.wake,
    this.drift,
    this.consistencyCaption,
    this.overnightCaption,
    this.stagesTitle = 'Sleep stages',
  });

  final int? score;

  /// "7:56", time asleep.
  final String? asleep;

  /// The hero's lines: the need met, the time in bed, the efficiency.
  final List<String> lines;

  /// What the score couldn't use.
  final String? missing;

  final List<StageSpan> stages;
  final List<AxisLabel> stageLabels;
  final List<StageTotal> totals;

  /// Tonight's need, "8:10", and what makes it; null for a range, which has no tonight.
  final String? tonight;
  final List<NeedRow> needRows;
  final String? bedBy;
  final String? wake;

  final ConsistencyView consistency;

  /// "±24 min".
  final String? drift;
  final String? consistencyCaption;

  final List<OvernightStat> overnight;
  final String? overnightCaption;

  /// The stages card's title: the night's, or the range's average night.
  final String stagesTitle;
}

String _partName(SleepMissingPart part) => switch (part) {
  SleepMissingPart.duration => 'duration',
  SleepMissingPart.consistency => 'consistency',
  SleepMissingPart.efficiency => 'efficiency',
  SleepMissingPart.restorative => 'deep and REM',
};

/// "HH:MM" as "10:45 pm".
String? _hhmm(String? value, {bool suffix = true}) {
  if (value == null) return null;
  final parts = value.split(':');
  if (parts.length != 2) return null;
  final h = int.tryParse(parts[0]);
  final m = int.tryParse(parts[1]);
  if (h == null || m == null) return null;
  if (!suffix) {
    final hour = h % 12 == 0 ? 12 : h % 12;
    return '$hour:${m.toString().padLeft(2, '0')}';
  }
  return clockTime(h, m);
}

List<NeedRow> needRows(SleepNeed need) => [
  NeedRow(
    'Baseline need',
    need.baselineLearned
        ? 'learned from rest days'
        : 'the 8-hour default until it’s learned',
    hoursMinutes(need.baselineS),
  ),
  NeedRow('Yesterday’s strain', switch (need.strain) {
    final s? => 'strain ${oneDecimal(s)}',
    null => null,
  }, signedHoursMinutes(need.strainS)),
  NeedRow(
    'Sleep debt',
    '${hoursMinutes(need.debtS)} owed this week',
    signedHoursMinutes(need.repaymentS),
  ),
  NeedRow(
    'Naps',
    null,
    need.napsS > 0 ? signedHoursMinutes(-need.napsS) : '0:00',
  ),
];

/// Hours from the midnight before [wakeDate] of [at] on the clock at [offset].
double _clockHours(DateTime at, int? offset, DateTime wakeDate) {
  final local = localTime(at, offset);
  final midnight = DateTime.utc(wakeDate.year, wakeDate.month, wakeDate.day);
  final asUtc = DateTime.utc(
    local.year,
    local.month,
    local.day,
    local.hour,
    local.minute,
  );
  return asUtc.difference(midnight).inMinutes / 60;
}

ConsistencyView consistencyView(List<SleepTimes> nights, String? bedBy) =>
    _consistency([
      for (final n in nights)
        (
          label: _weekdays[_date(n.date).weekday - 1],
          bed: n.bedAt == null
              ? null
              : _clockHours(n.bedAt!, n.utcOffsetMin, _date(n.date)),
          wake: n.wakeAt == null
              ? null
              : _clockHours(n.wakeAt!, n.utcOffsetMin, _date(n.date)),
        ),
    ], bedBy);

ConsistencyView _consistency(List<NightBar> bars, String? bedBy) {
  double? bed;
  if (_hhmm(bedBy) != null) {
    final parts = bedBy!.split(':');
    final h = int.parse(parts[0]) + int.parse(parts[1]) / 60;
    bed = h >= 12 ? h - 24 : h;
  }
  final hours = [
    for (final b in bars) ...[?b.bed, ?b.wake],
    if (bed != null) ...[bed, bed + 0.5],
  ];
  final start = math.min(
    -3.0,
    hours.isEmpty ? -3.0 : hours.reduce(math.min).floorToDouble(),
  );
  final end = math.max(
    8.0,
    hours.isEmpty ? 8.0 : hours.reduce(math.max).ceilToDouble(),
  );
  return ConsistencyView(
    nights: bars,
    start: start,
    end: end,
    labels: [
      for (final h in [-2.0, 0.0, 4.0, 7.0])
        if (h > start && h < end)
          (h, clockTime((h % 24).round(), 0, compact: true)),
    ],
    bedBy: bed,
  );
}

/// The Sleep screen's content from the server's [day].
SleepView sleepView(SleepDay day) {
  final night = day.night;
  final need = day.need;
  final lines = <String>[];
  if (night != null) {
    lines.add(
      'Need ${hoursMinutes(need.totalS)} · ${percent(need.totalS > 0 ? math.min(night.asleepS / need.totalS, 9.99) : 1)} met',
    );
    if ((night.bedAt, night.wakeAt) case (final bed?, final wake?)) {
      final b = localTime(bed, night.utcOffsetMin);
      final w = localTime(wake, night.utcOffsetMin);
      lines.add(
        'In bed ${clockTime(b.hour, b.minute)} – ${clockTime(w.hour, w.minute)}',
      );
    }
    if (night.efficiency case final e?) lines.add('Efficiency ${percent(e)}');
  } else {
    lines.add('No night recorded. Need ${hoursMinutes(need.totalS)}.');
  }
  final asleep = night?.asleepS ?? 0;
  StageTotal? total(
    StageKind stage,
    String label,
    double? seconds, [
    StageUsual? usual,
  ]) => seconds == null
      ? null
      : StageTotal(stage, label, hoursMinutes(seconds), switch ((
          asleep > 0 ? percent(seconds / asleep) : null,
          usual,
        )) {
          (final share?, final usual?) => '$share · ${usual.value}',
          (final share, _) => share,
        });
  final wakes = night?.awakeCount;
  final missing = day.missing;
  final tonight = day.tonight;
  final hypnogram = night == null ? null : _hypnogram(night);
  return SleepView(
    score: day.score,
    asleep: night == null ? null : hoursMinutes(night.asleepS),
    lines: lines,
    missing: switch (day.status) {
      SleepStatus.calibrating => 'Sleep is scored after 14 days of sleep data.',
      SleepStatus.noSleep => null,
      SleepStatus.scored when missing.isNotEmpty =>
        'Scored without ${[for (final m in missing) _partName(m.part$)].join(' and ')}: '
            '${missing.any((m) => m.reason == ScoreMissingReason.buildingBaseline) ? 'not enough nights yet' : 'no data for it last night'}.',
      _ => null,
    },
    stages: hypnogram?.spans ?? const [],
    stageLabels: hypnogram?.labels ?? const [],
    totals: [
      ?total(StageKind.deep, 'Deep', night?.deepS, night?.deepUsual),
      ?total(StageKind.rem, 'REM', night?.remS, night?.remUsual),
      ?total(StageKind.light, 'Light', night?.lightS, night?.lightUsual),
      if (night?.awakeS case final awake?)
        StageTotal(
          StageKind.awake,
          'Awake',
          hoursMinutes(awake),
          wakes == null ? null : '$wakes ${wakes == 1 ? 'wake' : 'wakes'}',
        ),
    ],
    tonight: hoursMinutes(tonight.need.totalS),
    needRows: needRows(tonight.need),
    bedBy: _hhmm(tonight.bedBy),
    wake: _hhmm(tonight.wake, suffix: false),
    consistency: consistencyView(day.consistency, tonight.bedBy),
    drift: switch (day.driftMin) {
      final d? => '±${d.round()} min',
      null => null,
    },
    consistencyCaption: day.consistencyNote?.text,
    overnightCaption: day.overnightNote?.text,
    overnight: [
      if (day.lowestHr case final hr?)
        (
          value: '${hr.round()} bpm',
          label: switch (day.lowestHrAt) {
            final at? => 'Lowest HR, ${_clockAt(at, night?.utcOffsetMin)}',
            null => 'Lowest HR',
          },
        )
      else if (day.restingHr case final hr?)
        (value: '${hr.round()} bpm', label: 'Resting HR'),
      if (day.hrvMs case final hrv?)
        (value: '${hrv.round()} ms', label: 'HRV average'),
      if (day.breathingRate case final rate?)
        (value: oneDecimal(rate), label: 'Breaths / min'),
    ],
  );
}

/// [at] on the night's clock: "3:12 am".
String _clockAt(DateTime at, int? utcOffsetMin) {
  final t = localTime(at, utcOffsetMin);
  return clockTime(t.hour, t.minute);
}

/// The hypnogram's row for a stage the server sent. Sleep the source didn't stage goes on the Light row, the
/// lightest sleep there is.
StageKind _stageKind(SleepSpanStage stage) => switch (stage) {
  SleepSpanStage.deep => StageKind.deep,
  SleepSpanStage.light || SleepSpanStage.asleep => StageKind.light,
  SleepSpanStage.rem => StageKind.rem,
  SleepSpanStage.awake => StageKind.awake,
};

/// The [night]'s stretches along the night, from going to bed (or the first stretch) to waking (or the last), and
/// the times under them: the hour nearest each end, and every other whole hour between that is at least 1.5 hours
/// from both. Null without a timeline.
({List<StageSpan> spans, List<AxisLabel> labels})? _hypnogram(
  SleepNight night,
) {
  final timeline = [...?night.stages]
    ..sort((a, b) => a.start.compareTo(b.start));
  if (timeline.isEmpty) return null;
  var start = timeline.first.start;
  var end = timeline.map((s) => s.end).reduce((a, b) => a.isAfter(b) ? a : b);
  if (night.bedAt case final bed? when bed.isBefore(start)) start = bed;
  if (night.wakeAt case final wake? when wake.isAfter(end)) end = wake;
  final length = end.difference(start).inSeconds;
  if (length <= 0) return null;
  double at(DateTime t) =>
      (t.difference(start).inSeconds / length).clamp(0.0, 1.0);
  final spans = <StageSpan>[
    for (final s in timeline)
      if (s.end.isAfter(s.start))
        (stage: _stageKind(s.stage), start: at(s.start), end: at(s.end)),
  ];
  // Whole hours on the night's clock, counted from the hour nearest going to bed.
  final local = localTime(start, night.utcOffsetMin);
  final first = local.hour + (local.minute >= 30 ? 1 : 0);
  final startHours = local.hour + local.minute / 60;
  final hours = length / 3600;
  final firstAt = first - startHours;
  final last = first + (hours - firstAt).round();
  String label(int hour) => clockTime(hour % 24, 0, compact: true);
  final labels = <AxisLabel>[
    (at: 0, text: label(first), align: 0),
    for (var h = first + 2; h < last; h += 2)
      if (h - startHours >= 1.5 && hours - (h - startHours) >= 1.5)
        (at: (h - startHours) / hours, text: label(h), align: 0.5),
    if (last > first) (at: 1, text: label(last), align: 1),
  ];
  return (spans: spans, labels: labels);
}

final sleepProvider = FutureProvider.autoDispose.family<SleepView, String?>((
  ref,
  date,
) async {
  final api = ref.watch(apiProvider);
  final now = ref.watch(clockProvider)();
  final day = await api.getSleepDay(
    date ?? isoDate(now),
    timeZone: await ref.watch(timeZoneProvider).at(now),
  );
  return sleepView(day);
});

// --- Ranges ---------------------------------------------------------------------------------------------------

/// The ranges the detail screens' control offers, in its order: the day (or night), then Week, Month and 6M.
const scoreRanges = <ScoreRange?>[
  null,
  ScoreRange.week,
  ScoreRange.month,
  ScoreRange.sixMonths,
];

/// A range of the detail screens on [date] (today when null).
typedef RangeKey = ({String? date, ScoreRange range});

/// The range's length as the cards' titles write it: "7 days", "30 days", "6 months".
String rangeLength(ScoreRange range) => switch (range) {
  ScoreRange.week => '7 days',
  ScoreRange.month => '30 days',
  ScoreRange.sixMonths => '6 months',
};

/// The bars' card title: "Last 7 days", "Last 30 days", "Last 26 weeks".
String rangeLast(ScoreRange range) => switch (range) {
  ScoreRange.week => 'Last 7 days',
  ScoreRange.month => 'Last 30 days',
  ScoreRange.sixMonths => 'Last 26 weeks',
};

/// The label under each of a range's points: each weekday for a week; every 7th day back from the last for a month;
/// the month where it changes for 6 months. Unlabelled points get an empty label.
List<String> rangeLabels(List<String> ends, ScoreRange range) {
  final dates = [for (final d in ends) _date(d)];
  final n = dates.length;
  return [
    for (final (i, d) in dates.indexed)
      switch (range) {
        ScoreRange.week => _weekdays[d.weekday - 1],
        ScoreRange.month => (n - 1 - i) % 7 == 0 ? '${d.day}' : '',
        ScoreRange.sixMonths =>
          i > 0 && dates[i - 1].month != d.month ? _months[d.month - 1] : '',
      },
  ];
}

List<DayBar> _rangeBars(List<RangeValue> points, ScoreRange range) {
  final labels = rangeLabels([for (final p in points) p.to], range);
  return [
    for (final (i, p) in points.indexed) (value: p.value, label: labels[i]),
  ];
}

/// A range's series as the Day tab's daily series, each point at its last day.
DaySeries _asDaily(RangeSeries series) => DaySeries(
  days: [for (final p in series.points) DayValue(date: p.to, value: p.value)],
  low: series.low,
  high: series.high,
  baseline: series.baseline,
);

String _counted(int n, String one, String many) => '$n ${n == 1 ? one : many}';

/// "4 green, 2 yellow and 1 red morning" from [levels], leaving out the levels with none.
String levelWords(LevelCounts levels) {
  final parts = [
    if (levels.green > 0) '${levels.green} green',
    if (levels.yellow > 0) '${levels.yellow} yellow',
    if (levels.red > 0) '${levels.red} red',
  ];
  final total = levels.green + levels.yellow + levels.red;
  final words = parts.length == 1
      ? parts.first
      : '${parts.sublist(0, parts.length - 1).join(', ')} and ${parts.last}';
  return '$words ${total == 1 ? 'morning' : 'mornings'}';
}

/// The Recovery screen's content over a range: the mean score, each input's mean part, HRV and resting heart rate
/// over the range, and the score of each point. Nothing moved a whole range, so there is no "Things that moved it".
RecoveryView recoveryRangeView(RecoveryRange r, DateTime now) {
  final range = r.range;
  final level = r.level;
  final hrv = r.hrv;
  final restingHr = r.restingHr;
  final daily = range != ScoreRange.sixMonths;
  return RecoveryView(
    level: level,
    score: r.score,
    badge: switch (range) {
      ScoreRange.week => '7-day average',
      ScoreRange.month => '30-day average',
      ScoreRange.sixMonths => '6-month average',
    },
    reason: r.scored == 0
        ? 'No scored mornings in these ${rangeLength(range)}.'
        : '${levelWords(r.levels)} in these ${rangeLength(range)}.',
    components: [
      for (final (i, c) in r.components.indexed)
        ComponentView(
          name: _inputName(c.input),
          note: [
            if (c.value case final v?) _inputValue(c.input, v),
            '${(c.weight * 100).round()}%${i == 0 ? ' weight' : ''}',
          ].join(' · '),
          z: c.z,
        ),
    ],
    baselineNote: r.components.isEmpty ? null : 'mean of the mornings',
    componentsTitle: 'What made these scores',
    hrv: _rangeSeriesView(
      hrv,
      now,
      daily: daily,
      unit: 'ms',
      caption: hrv.low == null
          ? 'ms average'
          : 'ms average · band = your normal range',
      percent: true,
    ),
    restingHr: _rangeSeriesView(
      restingHr,
      now,
      daily: daily,
      unit: 'bpm',
      percent: false,
    ),
    hrvTitle: 'HRV · ${rangeLength(range)}',
    restingHrTitle: 'Resting HR · ${rangeLength(range)}',
    week: _rangeBars(r.history, range),
    weekTitle: rangeLast(range),
  );
}

/// A range's series card: its mean as the big number (HRV only), and the change of the mean against the baseline.
SeriesView? _rangeSeriesView(
  RangeSeries series,
  DateTime now, {
  required bool daily,
  required String unit,
  required bool percent,
  String? caption,
}) {
  if (series.points.every((p) => p.value == null)) return null;
  final mean = series.mean;
  final baseline = series.baseline;
  String? change;
  var better = true;
  if (mean != null && baseline != null && baseline > 0) {
    if (percent) {
      final share = mean / baseline - 1;
      change = '${signed(share * 100)}%';
      better = share >= 0;
    } else {
      final diff = mean - baseline;
      change = '${signed(diff)} $unit';
      better = diff.round() <= 0;
    }
  }
  return SeriesView(
    chart: dailyChart(_asDaily(series), now, middle: daily),
    value: caption == null ? null : mean?.round().toString(),
    caption: caption,
    change: change,
    better: better,
  );
}

/// Time in a zone over a range: minutes under 100, else whole hours.
String zoneTime(int minutes) =>
    minutes < 100 ? '$minutes min' : '${(minutes / 60).round()} h';

/// "1 h 05 min" or "34 min".
String _duration(double seconds) {
  final minutes = (seconds / 60).round();
  return minutes >= 60
      ? '${minutes ~/ 60} h ${minutes % 60} min'
      : '$minutes min';
}

/// The Strain screen's content over a range: the mean day against no target, the activities by type, time in zones,
/// training load on the date and each point's mean day.
StrainView strainRangeView(StrainRange r) {
  final range = r.range;
  final load = r.load;
  final sessions = r.activities.fold(0, (n, a) => n + a.count);
  final minutes = r.heartRateZones.isEmpty
      ? const <int>[]
      : [
          for (var z = 1; z <= 5; z++)
            (r.heartRateZones
                        .where((s) => s.zone == z)
                        .fold(0, (sum, s) => sum + s.seconds) /
                    60)
                .round(),
        ];
  return StrainView(
    strain: r.strain,
    summary: [
      'Your average day over these ${rangeLength(range)}',
      if (sessions > 0)
        ', from ${_counted(sessions, 'activity', 'activities')}',
      if (r.steps case final steps?)
        '${sessions > 0 ? ' and' : ', from'} ${thousands(steps)} steps a day',
      '.',
      if (r.steps == null) ' No steps, so this is your activities alone.',
    ].join(),
    throughDay: null,
    activities: [
      for (final a in r.activities)
        ActivityView(
          kind: kindOf(a.sport.value, a.typeKey),
          title: _typeTitle(a.typeKey),
          note: [
            _duration(a.durationS),
            if (a.distanceM case final m? when m > 0)
              '${(m / 1000).toStringAsFixed(1)} km',
            'avg strain ${oneDecimal(a.strain)}',
          ].join(' · '),
          strain: '${a.count}',
          unit: a.count == 1 ? 'session' : 'sessions',
        ),
      if (r.steps case final steps?)
        ActivityView(
          kind: ActivityKind.steps,
          title: 'Steps and daily movement',
          note: '${thousands(steps)} steps a day',
          strain: null,
        ),
    ],
    zones: minutes,
    zoneLabels: [for (final m in minutes) zoneTime(m)],
    zonesTitle: 'Heart-rate zones · ${rangeLength(range)}',
    load: LoadView(
      fitness: load.fitness.round().toString(),
      fatigue: load.fatigue.round().toString(),
      form: signed(load.form),
      formPositive: load.form.round() >= 0,
      state: switch (load.state) {
        TrainingLoadState.building => 'Building',
        TrainingLoadState.maintaining => 'Maintaining',
        TrainingLoadState.detraining => 'Detraining',
        TrainingLoadState.overreaching => 'Overreaching',
        null => null,
      },
      ratio: load.acuteChronic,
    ),
    week: _rangeBars(r.history, range),
    weekTitle: rangeLast(range),
  );
}

/// "23:05" as hours from midnight, before midnight negative: -0.92.
double? _hoursOf(String? hhmm, {required bool bed}) {
  if (hhmm == null) return null;
  final parts = hhmm.split(':');
  if (parts.length != 2) return null;
  final h = int.tryParse(parts[0]);
  final m = int.tryParse(parts[1]);
  if (h == null || m == null) return null;
  final hours = h + m / 60;
  return bed && hours >= 12 ? hours - 24 : hours;
}

/// The Sleep screen's content over a range: the mean night and its score, the average stages, each point's usual
/// bed and wake times and the mean overnight figures. A range has no tonight, so no need card.
SleepView sleepRangeView(SleepRange r) {
  final range = r.range;
  final asleep = r.asleepS;
  final need = r.needS;
  final lines = <String>[];
  if (asleep == null) {
    lines.add('No nights recorded in these ${rangeLength(range)}.');
  } else {
    if (need != null) {
      lines.add(
        'Need ${hoursMinutes(need)} · ${percent(need > 0 ? math.min(asleep / need, 9.99) : 1)} met',
      );
    }
    if ((_hhmm(r.bed), _hhmm(r.wake)) case (final bed?, final wake?)) {
      lines.add('Usually in bed $bed – $wake');
    }
    if (r.efficiency case final e?) lines.add('Efficiency ${percent(e)}');
  }
  StageTotal? total(
    StageKind stage,
    String label,
    double? seconds, {
    bool share = true,
  }) => seconds == null
      ? null
      : StageTotal(
          stage,
          label,
          hoursMinutes(seconds),
          share && asleep != null && asleep > 0
              ? percent(seconds / asleep)
              : null,
        );
  final labels = rangeLabels([for (final p in r.consistency) p.to], range);
  return SleepView(
    score: r.score,
    asleep: asleep == null ? null : hoursMinutes(asleep),
    lines: lines,
    missing: asleep != null && r.scored == 0
        ? 'Sleep is scored after 14 days of sleep data.'
        : null,
    stagesTitle: 'Average night',
    totals: [
      ?total(StageKind.deep, 'Deep', r.deepS),
      ?total(StageKind.rem, 'REM', r.remS),
      ?total(StageKind.light, 'Light', r.lightS),
      ?total(StageKind.awake, 'Awake', r.awakeS, share: false),
    ],
    consistency: r.nights == 0
        ? _consistency(const [], null)
        : _consistency([
            for (final (i, p) in r.consistency.indexed)
              (
                label: labels[i],
                bed: _hoursOf(p.bed, bed: true),
                wake: _hoursOf(p.wake, bed: false),
              ),
          ], null),
    drift: switch (r.driftMin) {
      final d? => '±${d.round()} min',
      null => null,
    },
    overnight: [
      if (r.restingHr case final hr?)
        (value: '${hr.round()} bpm', label: 'Resting HR'),
      if (r.hrvMs case final hrv?)
        (value: '${hrv.round()} ms', label: 'HRV average'),
    ],
  );
}

final recoveryRangeProvider = FutureProvider.autoDispose
    .family<RecoveryView, RangeKey>((ref, key) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      final r = await api.getRecoveryRange(
        key.date ?? isoDate(now),
        range: key.range,
        timeZone: await ref.watch(timeZoneProvider).at(now),
      );
      return recoveryRangeView(r, now);
    });

final strainRangeProvider = FutureProvider.autoDispose
    .family<StrainView, RangeKey>((ref, key) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      final r = await api.getStrainRange(
        key.date ?? isoDate(now),
        range: key.range,
        timeZone: await ref.watch(timeZoneProvider).at(now),
      );
      return strainRangeView(r);
    });

final sleepRangeProvider = FutureProvider.autoDispose
    .family<SleepView, RangeKey>((ref, key) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      final r = await api.getSleepRange(
        key.date ?? isoDate(now),
        range: key.range,
        timeZone: await ref.watch(timeZoneProvider).at(now),
      );
      return sleepRangeView(r);
    });
