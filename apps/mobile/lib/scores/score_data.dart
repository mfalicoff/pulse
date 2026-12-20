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
  });

  final ActivityKind kind;
  final String title;
  final String note;
  final String? strain;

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
  });

  final double strain;
  final StrainTarget? target;

  /// The sentence under the gauge.
  final String summary;
  final LineChartView throughDay;

  /// Whether [throughDay] has the planned session's dashed projection.
  final bool planned;

  final List<ActivityView> activities;

  /// Minutes in zones 1 to 5; empty without heart rate and zones.
  final List<int> zones;
  final LoadView load;
  final List<DayBar> week;
}

ActivityKind activityKind(DayActivity a) {
  final type = a.typeKey.toLowerCase();
  if (type.contains('walk') || type.contains('hik')) return ActivityKind.walk;
  return switch (a.sport) {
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
  final words = a.typeKey.replaceAll('_', ' ').trim();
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
          strain: null,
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
    required this.tonight,
    required this.needRows,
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

  /// Tonight's need, "8:10", and what makes it.
  final String tonight;
  final List<NeedRow> needRows;
  final String? bedBy;
  final String? wake;

  final ConsistencyView consistency;

  /// "±24 min".
  final String? drift;
  final String? consistencyCaption;

  final List<OvernightStat> overnight;
  final String? overnightCaption;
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

ConsistencyView consistencyView(List<SleepTimes> nights, String? bedBy) {
  final bars = <NightBar>[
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
  ];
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
    double? seconds, {
    bool share = true,
  }) => seconds == null
      ? null
      : StageTotal(
          stage,
          label,
          hoursMinutes(seconds),
          share && asleep > 0 ? percent(seconds / asleep) : null,
        );
  final missing = day.missing;
  final tonight = day.tonight;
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
    totals: [
      ?total(StageKind.deep, 'Deep', night?.deepS),
      ?total(StageKind.rem, 'REM', night?.remS),
      ?total(StageKind.light, 'Light', night?.lightS),
      ?total(StageKind.awake, 'Awake', night?.awakeS, share: false),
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
      if (day.restingHr case final hr?)
        (value: '${hr.round()} bpm', label: 'Resting HR'),
      if (day.hrvMs case final hrv?)
        (value: '${hrv.round()} ms', label: 'HRV average'),
    ],
  );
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
