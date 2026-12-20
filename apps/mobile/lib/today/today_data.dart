/// What Today shows, built from `pulse-api`'s day (`GET /api/v1/days/{date}`). The server computes every score; this
/// only words and orders what it sent, and says what each score is missing.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../offline/day_cache.dart';
import '../routines/muscles.dart';
import '../scores/score_routes.dart';
import '../settings/preferences.dart';
import '../theme/tokens.g.dart';
import '../time_zone.dart';
import '../train/train_data.dart' show isoDate;
import '../train/train_routes.dart';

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
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

/// The day above the title: "Friday 18 December".
String longDate(DateTime day) =>
    '${_weekdays[day.weekday - 1]} ${day.day} ${_months[day.month - 1]}';

/// A local time: "6:58 am", or "06:58" on a 24-hour clock.
String clockTime(DateTime t, {required bool clock12h}) {
  final m = t.minute.toString().padLeft(2, '0');
  if (!clock12h) return '${t.hour.toString().padLeft(2, '0')}:$m';
  final h = t.hour % 12 == 0 ? 12 : t.hour % 12;
  return '$h:$m ${t.hour < 12 ? 'am' : 'pm'}';
}

/// A duration in hours and minutes, as the sleep figures are written: "7:56".
String hoursMinutes(num seconds) {
  final minutes = (seconds / 60).round();
  return '${minutes ~/ 60}:${(minutes % 60).toString().padLeft(2, '0')}';
}

/// A whole number with thousands separated: "1,840".
String thousands(num value) {
  final digits = value.round().abs().toString();
  final out = StringBuffer(value.round() < 0 ? '-' : '');
  for (var i = 0; i < digits.length; i++) {
    if (i > 0 && (digits.length - i) % 3 == 0) out.write(',');
    out.write(digits[i]);
  }
  return out.toString();
}

/// How a data source is named in the timeline: "Garmin", "MacroFactor".
String sourceName(String source) => switch (source) {
  'garmin' => 'Garmin',
  'macrofactor' => 'MacroFactor',
  'health_connect' => 'Health Connect',
  'healthkit' => 'Apple Health',
  'phone' => 'your phone',
  _ => source,
};

/// The colour pair a score, an insight or a timeline row is drawn in: its domain's.
enum TodayDomain { recovery, strain, sleep, fuel, muscle }

/// A change against the baseline, coloured `recovery` when it is the good direction.
class StatChange {
  const StatChange(this.text, {required this.good});

  final String text;
  final bool good;
}

/// One figure under the recovery ring: "58 ms" over "HRV +6%".
class RecoveryStat {
  const RecoveryStat(this.value, this.label, {this.change});

  final String value;
  final String label;
  final StatChange? change;
}

/// The recovery hero: the ring, its number and verdict, and last night's figures.
class RecoveryHero {
  const RecoveryHero({this.score, required this.title, required this.stats});

  /// 0–100; null while there is no score.
  final int? score;

  /// The verdict, or what the score is waiting for.
  final String title;
  final List<RecoveryStat> stats;
}

/// A score tile: its ring (or Strain's gauge), its number and the line under it.
class ScoreTile {
  const ScoreTile({required this.value, required this.fill, this.caption});

  /// The number as shown: "6.8", "88", or "–" without one.
  final String value;

  /// How much of the ring is drawn, 0–1. For Strain, the share of its 0–21 scale.
  final double fill;
  final String? caption;
}

/// One card under "For you", from the server's insights (`Day.insights`).
class InsightView {
  const InsightView({
    required this.domain,
    required this.icon,
    required this.title,
    required this.body,
    this.action,
    this.route,
  });

  final TodayDomain domain;
  final PulseIcon icon;
  final String title;
  final String body;

  /// The link under the body: "See why".
  final String? action;

  /// Where [action] goes.
  final String? route;
}

/// What a timeline row is: its icon and colours.
enum TimelineKind { sleep, meals, activity, strength, planned }

/// One row of the day's timeline.
class TimelineEntry {
  const TimelineEntry({
    required this.kind,
    required this.title,
    required this.subtitle,
    this.value,
    this.unit,
    this.activityId,
  });

  final TimelineKind kind;
  final String title;
  final String subtitle;

  /// The figure at the right ("88", "1,840") over its [unit] ("sleep", "kcal").
  final String? value;
  final String? unit;

  /// The workout a row opens (`<source>:<source_id>`), for an activity.
  final String? activityId;
}

/// The whole of Today.
class TodayView {
  const TodayView({
    required this.date,
    this.syncLabel,
    this.offline = false,
    required this.recovery,
    required this.strain,
    required this.sleep,
    required this.fuel,
    required this.muscles,
    this.insights = const [],
    this.timeline = const [],
  });

  /// The local day shown. Offline, it can be an earlier day than today.
  final DateTime date;

  /// Next to the sync button: "Synced 6:58 am", or offline "Offline · 6:58 am".
  final String? syncLabel;

  /// Whether this is the cached day because the server couldn't be reached.
  final bool offline;
  final RecoveryHero recovery;
  final ScoreTile strain;
  final ScoreTile sleep;
  final ScoreTile fuel;
  final ScoreTile muscles;
  final List<InsightView> insights;
  final List<TimelineEntry> timeline;
}

/// Strain's scale runs to 21.
const strainMax = 21.0;

const _none = '–';

RecoveryHero _recovery(RecoverySummary r) {
  final score = r.status == RecoveryStatus.scored ? r.score : null;
  final title = switch (r.status) {
    RecoveryStatus.scored => r.title ?? 'Scored',
    RecoveryStatus.calibrating => 'Calibrating',
    RecoveryStatus.unavailable =>
      r.hrvMs == null && r.restingHr == null && r.asleepS == null
          ? 'No night recorded'
          : 'Not enough to score',
  };
  final hrvChange = r.hrvChangePct;
  final rhrChange = r.restingHrChange;
  return RecoveryHero(
    score: score,
    title: title,
    stats: [
      RecoveryStat(
        r.hrvMs == null ? _none : '${r.hrvMs!.round()} ms',
        'HRV',
        change: hrvChange == null || hrvChange.round() == 0
            ? null
            : StatChange(_signed(hrvChange.round(), '%'), good: hrvChange > 0),
      ),
      RecoveryStat(
        r.restingHr == null ? _none : '${r.restingHr!.round()} bpm',
        'Resting HR',
        change: rhrChange == null || rhrChange.round() == 0
            ? null
            : StatChange(_signed(rhrChange.round(), ''), good: rhrChange < 0),
      ),
      RecoveryStat(
        r.asleepS == null ? _none : hoursMinutes(r.asleepS!),
        'Asleep',
      ),
    ],
  );
}

/// "+6%", "−2": a true minus sign, as the card writes it.
String _signed(int value, String unit) =>
    value > 0 ? '+$value$unit' : '−${-value}$unit';

ScoreTile _strain(StrainSummary s) {
  final target = s.target;
  return ScoreTile(
    value: s.strain.toStringAsFixed(1),
    fill: (s.strain / strainMax).clamp(0, 1),
    caption: target != null
        ? 'Target ${target.low.round()}–${target.high.round()}'
        : s.missing.contains(StrainSummaryMissingItem.steps)
        ? 'No steps yet'
        : 'No target yet',
  );
}

ScoreTile _sleep(SleepSummary s) {
  final score = s.score;
  final asleep = s.asleepS;
  return ScoreTile(
    value: score?.toString() ?? _none,
    fill: (score ?? 0) / 100,
    caption: switch (s.status) {
      SleepStatus.noSleep => 'No night recorded',
      _ when asleep != null =>
        '${hoursMinutes(asleep)} of ${hoursMinutes(s.needS)} need',
      _ => 'Calibrating',
    },
  );
}

ScoreTile _fuel(FuelSummary f) {
  final score = f.score;
  final energy = f.energyKcal;
  final target = f.energyTargetKcal;
  return ScoreTile(
    value: score?.toString() ?? _none,
    fill: (score ?? 0) / 100,
    caption: energy == null || f.missing.contains(FuelMissing.food)
        ? 'No food logged'
        : target == null
        ? '${thousands(energy)} kcal'
        : '${thousands(energy)} of ${thousands(target)} kcal',
  );
}

/// Where the muscles under 40 are, as the tile says it: one muscle by name, else its regions ("Legs", "Upper body").
String? restingWords(List<Muscle> rest) {
  if (rest.isEmpty) return null;
  if (rest.length == 1) return muscleName(rest.single);
  final regions = <String>[
    for (final (group, muscles) in muscleGroups)
      if (rest.any(muscles.contains))
        switch (group) {
          'Lower body' => 'Legs',
          'Core' => 'Core',
          _ => 'Upper body',
        },
  ];
  if (regions.length == 1) return regions.single;
  final lower = [
    regions.first,
    for (final r in regions.skip(1)) r.toLowerCase(),
  ];
  return '${lower.sublist(0, lower.length - 1).join(', ')} and ${lower.last}';
}

ScoreTile _muscles(MuscleSummary m) {
  final overall = m.overall;
  final resting = restingWords(m.rest);
  return ScoreTile(
    value: overall == null ? _none : overall.readiness.round().toString(),
    fill: (overall?.readiness ?? 0) / 100,
    caption: resting != null
        ? '$resting need${m.rest.length == 1 ? 's' : ''} rest'
        : switch (overall?.band) {
            null => 'No training logged',
            MuscleBand.ready => 'Ready',
            MuscleBand.trainable => 'Trainable, go lighter',
            MuscleBand.recovering => 'Recovering',
            MuscleBand.rest => 'Rest',
          },
  );
}

/// How an activity's sport reads when it has no name: "Run", "Indoor cycling".
String activityTitle(DayActivity a) {
  final name = a.name?.trim();
  if (name != null && name.isNotEmpty) return name;
  final words = a.typeKey.replaceAll('_', ' ').trim();
  if (words.isEmpty) return 'Activity';
  return words[0].toUpperCase() + words.substring(1);
}

/// An activity's local start: its own UTC offset when it has one, else the phone's.
DateTime activityStart(DayActivity a) {
  final offset = a.utcOffsetMin;
  return offset == null
      ? a.startAt.toLocal()
      : a.startAt.toUtc().add(Duration(minutes: offset));
}

const _mealTypes = {'breakfast', 'lunch', 'dinner', 'snack'};

/// A meal's name: its meal type when the source gives one it knows, else from the phone's local time of day it
/// started (scoring.md, "Meal names").
String mealName(TimelineMeal meal) {
  final type = meal.mealType;
  if (type != null && _mealTypes.contains(type)) return type;
  final hour = meal.startAt.toLocal().hour;
  if (hour >= 4 && hour < 11) return 'breakfast';
  if (hour >= 11 && hour < 15) return 'lunch';
  if (hour >= 17 && hour < 22) return 'dinner';
  return 'snack';
}

/// The day's meals by name, in order and each once: "Breakfast, lunch, snack". `null` without a meal.
String? mealNames(List<TimelineMeal> meals) {
  final names = <String>[];
  for (final meal in meals) {
    final name = mealName(meal);
    if (!names.contains(name)) names.add(name);
  }
  if (names.isEmpty) return null;
  final text = names.join(', ');
  return text[0].toUpperCase() + text.substring(1);
}

TimelineEntry? _entry(TimelineItem item, {required bool clock12h}) {
  String at(DateTime t) => clockTime(t.toLocal(), clock12h: clock12h);
  final sources = item.sources.map(sourceName).join(', ');
  switch (item.kind) {
    case TimelineItemKind.sleep:
      final start = item.startAt;
      final end = item.endAt;
      return TimelineEntry(
        kind: TimelineKind.sleep,
        title: 'Sleep',
        subtitle: start != null && end != null
            ? '${at(start)} – ${at(end)}'
            : sources.isEmpty
            ? 'Last night'
            : 'from $sources',
        value: item.score?.toString(),
        unit: item.score == null ? null : 'sleep',
      );
    case TimelineItemKind.meals:
      final meals = item.meals;
      final energy = item.energyKcal;
      return TimelineEntry(
        kind: TimelineKind.meals,
        title:
            mealNames(item.mealDetails ?? const []) ??
            (meals == null ? 'Food' : (meals == 1 ? 'Meal' : 'Meals')),
        subtitle: [
          if (sources.isNotEmpty) 'from $sources',
          if (meals == null)
            'daily total'
          else
            meals == 1 ? '1 meal' : '$meals meals',
        ].join(' · '),
        value: energy == null ? null : thousands(energy),
        unit: energy == null ? null : 'kcal',
      );
    case TimelineItemKind.activity:
      final a = item.activity;
      if (a == null) return null;
      final minutes = (a.durationS / 60).round();
      return TimelineEntry(
        kind: a.sport == 'strength'
            ? TimelineKind.strength
            : TimelineKind.activity,
        title: activityTitle(a),
        subtitle: [
          clockTime(activityStart(a), clock12h: clock12h),
          '$minutes min',
          if (sources.isNotEmpty) sources,
        ].join(' · '),
        value: a.strain.toStringAsFixed(1),
        unit: 'strain',
        activityId: a.id,
      );
  }
}

/// Today from the server's [day]. [syncedOrSaved] is what the label says beside the sync button: when the day was
/// fetched for an [offline] one, else the last Garmin sync.
TodayView todayView(
  Day day, {
  bool offline = false,
  DateTime? fetchedAt,
  bool clock12h = false,
}) {
  final date = DateTime.parse(day.date);
  final synced = day.syncedAt;
  final String? label;
  if (offline && fetchedAt != null) {
    label = 'Offline · ${clockTime(fetchedAt.toLocal(), clock12h: clock12h)}';
  } else if (synced != null) {
    label = 'Synced ${clockTime(synced.toLocal(), clock12h: clock12h)}';
  } else {
    label = null;
  }
  return TodayView(
    date: DateTime(date.year, date.month, date.day),
    syncLabel: label,
    offline: offline,
    recovery: _recovery(day.recovery),
    strain: _strain(day.strain),
    sleep: _sleep(day.sleep),
    fuel: _fuel(day.fuel),
    muscles: _muscles(day.muscles),
    timeline: [
      for (final item in day.timeline) ?_entry(item, clock12h: clock12h),
    ],
    insights: [
      for (final insight in day.insights ?? const <DayInsight>[])
        insightView(insight, day.date),
    ],
  );
}

/// A "For you" card from the server's [insight], its link opening the screen it names on [date]. Fuel has no screen of
/// its own yet, so its card has no link.
InsightView insightView(DayInsight insight, String date) {
  final (domain, icon) = switch (insight.domain) {
    DayInsightDomain.recovery => (TodayDomain.recovery, PulseIcon.flame),
    DayInsightDomain.strain => (TodayDomain.strain, PulseIcon.heart),
    DayInsightDomain.sleep => (TodayDomain.sleep, PulseIcon.sleep),
    DayInsightDomain.fuel => (TodayDomain.fuel, PulseIcon.fuel),
    DayInsightDomain.muscle => (TodayDomain.muscle, PulseIcon.body),
  };
  final (String?, String?) link = switch (insight.link) {
    DayInsightLink.recovery => (
      'See why',
      ScoreRoutes.on(ScoreRoutes.recovery, date),
    ),
    DayInsightLink.strain => (
      'See why',
      ScoreRoutes.on(ScoreRoutes.strain, date),
    ),
    DayInsightLink.sleep => (
      'See why',
      ScoreRoutes.on(ScoreRoutes.sleep, date),
    ),
    DayInsightLink.train => ('Open muscle map', TrainRoutes.train),
    DayInsightLink.fuel || null => (null, null),
  };
  return InsightView(
    domain: domain,
    icon: icon,
    title: insight.title,
    body: insight.text,
    action: link.$1,
    route: link.$2,
  );
}

/// Today, fetched through the [DayCache]: the cached day with its timestamp when the server can't be reached.
final todayProvider = FutureProvider.autoDispose<TodayView>((ref) async {
  final api = ref.watch(apiProvider);
  final now = ref.watch(clockProvider)();
  final units = await ref.watch(unitSettingsProvider.future);
  final account = (await ref.read(authProvider.future)).account;
  final date = isoDate(now);
  final zone = await ref.watch(timeZoneProvider).at(now);
  Future<Map<String, dynamic>> load() async =>
      (await api.getDay(date, timeZone: zone)).toJson();
  // Signed out, the router is leaving for onboarding: keep loading rather than ask the server.
  if (account == null) return Completer<TodayView>().future;
  final cached = await ref
      .watch(dayCacheProvider)
      .fetch(
        view: CachedView.today,
        accountId: account.id,
        day: date,
        load: load,
      );
  return todayView(
    Day.fromJson(cached.data),
    offline: cached.fromCache,
    fetchedAt: cached.fetchedAt,
    clock12h: units.clock12h,
  );
});
