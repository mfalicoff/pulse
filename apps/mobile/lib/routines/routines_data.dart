/// The routines and the exercise catalogue, from `pulse-api`.
library;

import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../time_zone.dart';

/// The account's routines, by name, each with its place in the rotation and when it was last done, and the routine
/// next. Invalidate it after a routine or an exercise mapping changes.
final routineListProvider = FutureProvider.autoDispose<RoutineList>((
  ref,
) async {
  final now = ref.watch(clockProvider)();
  final api = ref.watch(apiProvider);
  final zone = await ref.watch(timeZoneProvider).at(now);
  return api.listRoutines(timeZone: zone);
});

/// The account's routines, by name ([routineListProvider]'s).
final routinesProvider = FutureProvider.autoDispose<List<Routine>>(
  (ref) async => (await ref.watch(routineListProvider.future)).routines,
);

/// The routines in the program's rotation, in its order.
List<Routine> rotationOf(List<Routine> routines) {
  final rotation = [
    for (final r in routines)
      if (r.rotationPosition != null) r,
  ];
  int byPlace(Routine a, Routine b) {
    final place = a.rotationPosition!.compareTo(b.rotationPosition!);
    return place != 0 ? place : a.id.compareTo(b.id);
  }

  return rotation..sort(byPlace);
}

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

/// When a routine was last done, as the list says it, from its local date (`2026-12-17`) and [now]: "Today",
/// "Yesterday", "3 days ago" within two weeks, then "9 Nov", with the year when it isn't this year's.
String lastDoneWords(String isoDate, DateTime now) {
  final d = DateTime.parse(isoDate);
  final day = DateTime.utc(d.year, d.month, d.day);
  final today = DateTime.utc(now.year, now.month, now.day);
  final days = today.difference(day).inDays;
  if (days <= 0) return 'Today';
  if (days == 1) return 'Yesterday';
  if (days < 14) return '$days days ago';
  final date = '${day.day} ${_months[day.month - 1]}';
  return day.year == today.year ? date : '$date ${day.year}';
}

/// Where a routine sits in the rotation, as the edit card's "In the rotation" row says it: [others] are the rest of
/// the rotation in order, and [position] the routine's place among them (0 for first), or null to go last.
String rotationWhere({
  required List<String> others,
  required int? position,
  required bool inRotation,
}) {
  if (!inRotation) return 'Not in the rotation';
  if (others.isEmpty) return 'The only routine in it';
  if (others.length == 1) return 'Alternates with ${others.single}';
  final at = math.min(position ?? others.length, others.length);
  final before = others[(at - 1) % others.length];
  final after = others[at % others.length];
  return 'After $before, before $after';
}

/// Every exercise the account can pick: the catalogue, then the account's own.
final exercisesProvider = FutureProvider.autoDispose<List<Exercise>>(
  (ref) async => (await ref.watch(apiProvider).listExercises()).exercises,
);

/// How the screens word a request that failed: the server couldn't be reached, or it refused.
String problemMessage(Object error) => switch (error) {
  NetworkException() =>
    "Can't reach your Pulse server. Check your connection and try again.",
  SessionExpiredException() => 'Your session ended. Sign in again.',
  ApiException(statusCode: >= 500) =>
    'The server had a problem. Try again in a moment.',
  _ => 'The server refused it. Try again, or check the app is up to date.',
};
