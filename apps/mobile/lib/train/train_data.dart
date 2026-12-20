/// What the Train and Log a routine screens show, built from `pulse-api`'s answers. The server computes every score;
/// this only words and orders what it sent.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../offline/day_cache.dart';
import '../routines/muscles.dart';
import '../routines/routines_data.dart';
import '../settings/preferences.dart';
import '../today/today_data.dart' as today_data show clockTime;
import '../time_zone.dart';

/// The reps in reserve the server assumes a routine exercise's sets end with when the routine sets none.
const assumedRir = 2;

/// "4 × 6 · RIR 2": a routine exercise's template sets and reps with the reps in reserve they are counted at.
String templateLine(RoutineExercise e) =>
    '${setsAndReps(e.sets, e.repsMin, e.repsMax)} · RIR ${e.rir ?? assumedRir}';

/// A local date as the API writes it: `2026-12-18`.
String isoDate(DateTime day) =>
    '${day.year.toString().padLeft(4, '0')}-'
    '${day.month.toString().padLeft(2, '0')}-'
    '${day.day.toString().padLeft(2, '0')}';

DateTime _date(String iso) {
  final d = DateTime.parse(iso);
  return DateTime(d.year, d.month, d.day);
}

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

/// A past or coming day near [today] as the muscle list says it: "Today", "Wed", or "9 Dec" more than 6 days away.
String shortDay(DateTime day, DateTime today) {
  final d = DateTime(day.year, day.month, day.day);
  final t = DateTime(today.year, today.month, today.day);
  final days = d.difference(t).inDays.abs();
  if (days == 0) return 'Today';
  if (days <= 6) return _weekdays[d.weekday - 1];
  return '${d.day} ${_months[d.month - 1]}';
}

/// When a muscle is ready again, after "ready": "Tonight" (later today, from 5 pm), "Today", "Tomorrow", "Sun", or
/// "Ready" once it is.
String readyWhen(DateTime? readyAt, DateTime now) {
  if (readyAt == null || !readyAt.isAfter(now)) return 'Ready';
  final local = readyAt.toLocal();
  final days = DateTime(
    local.year,
    local.month,
    local.day,
  ).difference(DateTime(now.year, now.month, now.day)).inDays;
  if (days <= 0) return local.hour >= 17 ? 'Tonight' : 'Today';
  if (days == 1) return 'Tomorrow';
  return shortDay(local, now);
}

/// How long ago a routine was last done, in its row: "today", "yesterday", "3 days ago", then "9 Dec" a week or more
/// back.
String lastDoneWhen(DateTime day, DateTime today) {
  final days = DateTime(
    today.year,
    today.month,
    today.day,
  ).difference(DateTime(day.year, day.month, day.day)).inDays;
  if (days <= 0) return 'today';
  if (days == 1) return 'yesterday';
  if (days <= 6) return '$days days ago';
  return '${day.day} ${_months[day.month - 1]}';
}

/// "1 set", "9 sets", "4.5 sets".
String setsWord(double sets) =>
    sets == 1 ? '1 set' : '${formatSets(sets)} sets';

/// The readiness band of [readiness] on 0–100: 80 ready, 60 trainable, 40 recovering, under 40 rest.
MuscleBand bandOf(double readiness) => readiness >= 80
    ? MuscleBand.ready
    : readiness >= 60
    ? MuscleBand.trainable
    : readiness >= 40
    ? MuscleBand.recovering
    : MuscleBand.rest;

// --- Train ---------------------------------------------------------------------------------------------------------

/// One muscle on the map and, when [line] is set, in the list.
class MuscleReading {
  const MuscleReading(this.muscle, this.readiness, this.band, {this.line});

  final Muscle muscle;

  /// 0–100, rounded.
  final int readiness;
  final MuscleBand band;

  /// The row's second line: "Wed · 9 sets · ready Sun". Null leaves the muscle out of the list: it wasn't trained in
  /// the last two weeks.
  final String? line;
}

/// The routine due next, with its template.
class NextRoutineView {
  const NextRoutineView({
    required this.id,
    required this.name,
    this.strain,
    this.note,
    this.exercises = const [],
  });

  final String id;
  final String name;

  /// The estimated strain, rounded: "7".
  final String? strain;

  /// Advice on how to do it today, from the server.
  final String? note;

  /// Each exercise and its template: ("Weighted pull-up", "4 × 6 · RIR 2").
  final List<(String, String)> exercises;
}

/// The hard sets chart.
class WeeklySetsView {
  const WeeklySetsView({
    required this.groups,
    this.low = 10,
    this.high = 20,
    this.note,
  });

  /// Each group's label and hard sets: ("Chest", 16).
  final List<(String, double)> groups;
  final double low;
  final double high;
  final String? note;
}

/// The Train screen's content.
class TrainView {
  const TrainView({
    required this.muscles,
    this.next,
    this.weekly,
    this.routineCount = 0,
    this.offlineLabel,
  });

  /// Beside the title when the server couldn't be reached: when the cached day shown was fetched, "Offline · 6:58 am",
  /// or "Offline · Wed 6:58 am" from an earlier day. Null online.
  final String? offlineLabel;

  /// Every muscle the server sent, lowest readiness first.
  final List<MuscleReading> muscles;
  final NextRoutineView? next;
  final WeeklySetsView? weekly;
  final int routineCount;

  /// The list's rows: the muscles trained in the last two weeks.
  List<MuscleReading> get listed => [
    for (final m in muscles)
      if (m.line != null) m,
  ];
}

/// How the chart labels each group.
String groupLabel(MuscleGroup group) => switch (group) {
  MuscleGroup.chest => 'Chest',
  MuscleGroup.back => 'Back',
  MuscleGroup.shoulders => 'Shoulders',
  MuscleGroup.arms => 'Arms',
  MuscleGroup.quads => 'Quads',
  MuscleGroup.hamstrings => 'Hams',
  MuscleGroup.glutes => 'Glutes',
};

/// "a", "a and b", "a, b and c".
String joinAnd(List<String> words) => switch (words.length) {
  0 => '',
  1 => words.single,
  _ => '${words.sublist(0, words.length - 1).join(', ')} and ${words.last}',
};

/// A muscle's line in the list: "Wed · 9 sets · ready Sun", "Wed · RDL · ready Tomorrow", "Run Thu · ready Tonight", "Mon · 8 sets · Ready".
String muscleLine(MuscleReadinessEntry entry, DateTime now) {
  final day = shortDay(_date(entry.lastTrained!), now);
  final activity = entry.lastActivity;
  final when = readyWhen(entry.readyAt, now);
  final ready = when == 'Ready' ? when : 'ready $when';
  if (entry.lastSets == null) {
    final what = switch (activity) {
      'run' => 'Run',
      'ride' => 'Ride',
      null => 'Cardio',
      final other => other,
    };
    return '$what $day · $ready';
  }
  final what = activity ?? setsWord(entry.lastSets!);
  return '$day · $what · $ready';
}

/// The Train screen's content from the train day and the routines. A muscle last trained more than [listDays] days
/// before the day stays on the map but leaves the list.
TrainView trainView(
  TrainDay day,
  List<Routine> routines,
  DateTime now, {
  int listDays = 14,
  String? offlineLabel,
}) {
  final today = _date(day.date);
  final next = day.nextRoutine;
  final routine = next == null
      ? null
      : routines.where((r) => r.id == next.routineId).firstOrNull;
  return TrainView(
    muscles: [
      for (final m in day.muscles)
        MuscleReading(
          m.muscle,
          m.readiness.round(),
          m.band,
          line:
              m.lastTrained != null &&
                  today.difference(_date(m.lastTrained!)).inDays <= listDays
              ? muscleLine(m, now)
              : null,
        ),
    ],
    next: next == null
        ? null
        : NextRoutineView(
            id: next.routineId,
            name: next.name,
            strain: next.estStrain?.round().toString(),
            note: next.advice?.text,
            exercises: [
              for (final e in routine?.exercises ?? const <RoutineExercise>[])
                (e.name, templateLine(e)),
            ],
          ),
    weekly: day.weeklySets.groups.isEmpty
        ? null
        : WeeklySetsView(
            groups: [
              for (final g in day.weeklySets.groups)
                (groupLabel(g.group), g.sets),
            ],
            low: day.weeklySets.growthLow,
            high: day.weeklySets.growthHigh,
            note: day.weeklySets.note?.text,
          ),
    routineCount: routines.length,
    offlineLabel: offlineLabel,
  );
}

/// What Train says beside its title offline: "Offline · 6:58 am" for a day fetched today, "Offline · Wed 6:58 am"
/// for one fetched earlier.
String offlineLabel(
  DateTime fetchedAt,
  DateTime now, {
  required bool clock12h,
}) {
  final local = fetchedAt.toLocal();
  final time = today_data.clockTime(local, clock12h: clock12h);
  final sameDay =
      local.year == now.year &&
      local.month == now.month &&
      local.day == now.day;
  return sameDay
      ? 'Offline · $time'
      : 'Offline · ${shortDay(local, now)} $time';
}

/// Today's train day and the routines, as the Train screen shows them. Read through the [DayCache], so offline it is
/// the last one fetched, with when.
final trainProvider = FutureProvider.autoDispose<TrainView>((ref) async {
  final api = ref.watch(apiProvider);
  final now = ref.watch(clockProvider)();
  final units = await ref.watch(unitSettingsProvider.future);
  final account = (await ref.read(authProvider.future)).account;
  final date = isoDate(now);
  final zone = await ref.watch(timeZoneProvider).at(now);
  // Signed out, the router is leaving for onboarding: keep loading rather than ask the server.
  if (account == null) return Completer<TrainView>().future;
  final routines = ref.watch(routinesProvider.future);
  final cached = await ref
      .watch(dayCacheProvider)
      .fetch(
        view: CachedView.train,
        accountId: account.id,
        day: date,
        load: () async {
          // Future.wait rethrows the first error as it is, so the cache sees a network error as one.
          final results = await Future.wait<Object>([
            api.getTrainDay(date, timeZone: zone),
            routines,
          ]);
          return {
            'train': (results[0] as TrainDay).toJson(),
            'routines': RoutineList(routines: results[1] as List<Routine>)
                .toJson(),
          };
        },
      );
  return trainView(
    TrainDay.fromJson(cached.data['train'] as Map<String, dynamic>),
    RoutineList.fromJson(cached.data['routines'] as Map<String, dynamic>)
        .routines,
    now,
    offlineLabel: cached.fromCache
        ? offlineLabel(cached.fetchedAt, now, clock12h: units.clock12h)
        : null,
  );
});

// --- Log a routine -------------------------------------------------------------------------------------------------

/// A routine's tag in the list: how likely it is, or a warning.
enum RoutineTagKind { likely, alsoLikely, warning, neutral }

/// A readiness after the session: the estimate and the range the template's sets leave.
class AfterReading {
  const AfterReading(this.name, this.readiness, {this.low, this.high});

  final String name;
  final int readiness;
  final int? low;
  final int? high;
}

/// One routine the session could have been.
class RoutineOption {
  const RoutineOption({
    required this.id,
    required this.name,
    required this.sub,
    this.tag,
    this.tagKind = RoutineTagKind.neutral,
    this.exercises = const [],
    this.rirNote = 'RIR assumed $assumedRir',
    this.usualMinutes,
    this.scale,
    this.after = const [],
  });

  final String id;
  final String name;

  /// "Last done 5 days ago · usual 55 min".
  final String sub;
  final String? tag;
  final RoutineTagKind tagKind;

  /// Each exercise and its template sets: ("Weighted pull-up", "4 × 6"), with its RIR ("4 × 6 · RIR 1") when the
  /// exercises don't all share one.
  final List<(String, String)> exercises;

  /// The template card's note on reps in reserve: "RIR assumed 2", or "RIR per exercise" when they differ.
  final String rirNote;
  final int? usualMinutes;

  /// The share the session's sets count at against the usual length, in percent (95), when it scales them.
  final int? scale;

  /// Its muscles' readiness after it, lowest first.
  final List<AfterReading> after;
}

/// The Log a routine screen's content.
class LogRoutineView {
  const LogRoutineView({
    required this.sessionId,
    required this.source,
    required this.title,
    required this.detail,
    required this.minutes,
    required this.options,
    this.picked,
  });

  /// The strength session's id, for the pick.
  final String sessionId;

  /// Where it was detected: "Garmin".
  final String source;

  /// "Strength training · 6:10–7:02 pm".
  final String title;

  /// "52 min · avg HR 118 · 310 kcal", each part the session has.
  final String detail;
  final int minutes;
  final List<RoutineOption> options;

  /// The routine linked to the session already, by id.
  final String? picked;
}

/// How the screen names a session's source.
String sourceName(String source) => switch (source) {
  'garmin' => 'Garmin',
  'health_connect' => 'Health Connect',
  'healthkit' => 'Apple Health',
  'macrofactor' || 'workouts-csv' => 'MacroFactor',
  _ => source,
};

/// "6:10 pm", "7 am".
String clockTime(DateTime t) {
  final local = t.toLocal();
  final h = local.hour % 12 == 0 ? 12 : local.hour % 12;
  final m = local.minute.toString().padLeft(2, '0');
  return '$h:$m ${local.hour < 12 ? 'am' : 'pm'}';
}

/// "6:10–7:02 pm", or "11:40 am–12:30 pm" across noon.
String timeRange(DateTime start, DateTime end) {
  final a = clockTime(start);
  final b = clockTime(end);
  final sameHalf = (start.toLocal().hour < 12) == (end.toLocal().hour < 12);
  return sameHalf ? '${a.substring(0, a.length - 3)}–$b' : '$a–$b';
}

/// The group a not-ready warning names: "Legs not ready".
String notReadyTag(List<Muscle> muscles) {
  String group(Muscle m) => switch (m) {
    Muscle.quads ||
    Muscle.glutes ||
    Muscle.hamstrings ||
    Muscle.adductors ||
    Muscle.calves => 'Legs',
    Muscle.chest => 'Chest',
    Muscle.lats || Muscle.upperBack || Muscle.lowerBack => 'Back',
    Muscle.frontDelts || Muscle.sideDelts || Muscle.rearDelts => 'Shoulders',
    Muscle.biceps || Muscle.triceps || Muscle.forearms => 'Arms',
    Muscle.abs => 'Core',
  };
  final groups = {for (final m in muscles) group(m)};
  return groups.length == 1
      ? '${groups.single} not ready'
      : 'Muscles not ready';
}

/// The Log a routine screen's content for [session], from the routines, the train day's previews of the session as
/// each routine, and the sessions before it (for when each routine was last done). The session's suggestions come
/// first; a routine whose primary muscles aren't ready is tagged with a warning; one not done in four weeks is
/// "Rare".
LogRoutineView logRoutineView(
  StrengthSession session,
  List<Routine> routines,
  TrainDay? day,
  List<StrengthSession> history,
  DateTime now,
) {
  final minutes = (session.durationS / 60).round();
  final previews = {
    for (final p in day?.routines ?? const <RoutinePreview>[]) p.routineId: p,
  };
  final lastDone = <String, DateTime>{};
  for (final s in history) {
    final id = s.routine?.id;
    if (id == null || s.id == session.id) continue;
    final d = _date(s.localDate);
    if (lastDone[id] == null || d.isAfter(lastDone[id]!)) lastDone[id] = d;
  }
  final suggested = [for (final r in session.suggestions) r.id];
  final ordered = [
    for (final id in suggested) ?routines.where((r) => r.id == id).firstOrNull,
    for (final r in routines)
      if (!suggested.contains(r.id)) r,
  ];
  final today = DateTime(now.year, now.month, now.day);
  return LogRoutineView(
    sessionId: session.id,
    source: sourceName(session.sources.firstOrNull ?? ''),
    title:
        '${session.name ?? 'Strength training'} · '
        '${timeRange(session.startAt, session.startAt.add(Duration(seconds: session.durationS.round())))}',
    detail: [
      '$minutes min',
      if (session.avgHrBpm case final hr?) 'avg HR ${hr.round()}',
      if (session.energyKcal case final kcal?) '${kcal.round()} kcal',
    ].join(' · '),
    minutes: minutes,
    picked: session.routine?.id,
    options: [
      for (final r in ordered)
        _option(
          r,
          previews[r.id],
          lastDone[r.id],
          suggested.indexOf(r.id),
          today,
          minutes,
        ),
    ],
  );
}

RoutineOption _option(
  Routine r,
  RoutinePreview? preview,
  DateTime? lastDone,
  int rank,
  DateTime today,
  int minutes,
) {
  final notReady = preview?.notReady ?? const <Muscle>[];
  final rare = lastDone == null || today.difference(lastDone).inDays > 28;
  final (tag, kind) = notReady.isNotEmpty
      ? (notReadyTag(notReady), RoutineTagKind.warning)
      : rank == 0
      ? ('Likely', RoutineTagKind.likely)
      : rank == 1
      ? ('Also likely', RoutineTagKind.alsoLikely)
      : rare
      ? ('Rare', RoutineTagKind.neutral)
      : (null, RoutineTagKind.neutral);
  final after = [...?preview?.after]
    ..sort((a, b) => a.readiness.compareTo(b.readiness));
  final rirs = {for (final e in r.exercises) e.rir ?? assumedRir};
  final sameRir = rirs.length <= 1;
  final rir = rirs.firstOrNull ?? assumedRir;
  return RoutineOption(
    id: r.id,
    name: r.name,
    sub: [
      lastDone == null
          ? 'Not done yet'
          : 'Last done ${lastDoneWhen(lastDone, today)}',
      if (r.usualMinutes case final m?) 'usual $m min',
    ].join(' · '),
    tag: tag,
    tagKind: kind,
    usualMinutes: r.usualMinutes,
    scale: switch (preview?.scale) {
      final scale? => (scale * 100).round(),
      null => setsScale(minutes, r.usualMinutes),
    },
    rirNote: sameRir ? 'RIR assumed $rir' : 'RIR per exercise',
    exercises: [
      for (final e in r.exercises)
        (
          e.name,
          sameRir ? setsAndReps(e.sets, e.repsMin, e.repsMax) : templateLine(e),
        ),
    ],
    after: [
      for (final a in after.take(3))
        AfterReading(
          muscleName(a.muscle),
          a.readiness.round(),
          low: a.range?.low.round(),
          high: a.range?.high.round(),
        ),
    ],
  );
}

/// The share the session's sets count at against the routine's usual length, as the server scales template sets:
/// between 70% and 130%. Null without a usual length.
int? setsScale(int minutes, int? usual) {
  if (usual == null || usual <= 0) return null;
  return (minutes / usual * 100).round().clamp(70, 130);
}

/// The strength session to log: [sessionId], or else the latest one of the last two days with no routine, or the
/// latest one. Null when there is none.
StrengthSession? sessionToLog(
  List<StrengthSession> sessions,
  String? sessionId,
) {
  if (sessionId != null) {
    return sessions.where((s) => s.id == sessionId).firstOrNull;
  }
  final unlinked = sessions.where((s) => s.routine == null);
  return unlinked.lastOrNull ?? sessions.lastOrNull;
}

/// The Log a routine screen's content for the session [sessionId] (or the one to log), or null without a session.
final logRoutineProvider = FutureProvider.autoDispose
    .family<LogRoutineView?, String?>((ref, sessionId) async {
      final api = ref.watch(apiProvider);
      final now = ref.watch(clockProvider)();
      final zone = await ref.watch(timeZoneProvider).at(now);
      final today = isoDate(now);
      final results = await (
        api.listStrengthSessions(
          from: isoDate(now.subtract(const Duration(days: 91))),
          to: today,
          timeZone: zone,
        ),
        ref.watch(routinesProvider.future),
      ).wait;
      final sessions = results.$1.sessions;
      final recent = sessionId != null
          ? sessions
          : [
              for (final s in sessions)
                if (!_date(s.localDate).isBefore(
                  _date(isoDate(now.subtract(const Duration(days: 1)))),
                ))
                  s,
            ];
      final session = sessionToLog(recent, sessionId);
      if (session == null) return null;
      // Each routine's preview is this session done as it: scaled by its length, its own sets not counted twice.
      final day = await api.getTrainDay(
        today,
        timeZone: zone,
        sessionId: session.id,
      );
      return logRoutineView(session, results.$2, day, sessions, now);
    });
