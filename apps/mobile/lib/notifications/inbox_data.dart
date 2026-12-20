/// The notification inbox (the `inbox` card): every notification the server raised for the account in the last 90
/// days, newest first, from `GET /api/v1/notifications`. A notification is unread until it is opened on any device
/// (`opened_at`); opening one here tells the server (`POST /api/v1/notifications/{id}/opened`).
///
/// A "which routine?" notification answers in place: the inbox reads the strength session it is about and offers its
/// two likeliest routines, as the notification's actions do. A pick goes through the write queue, like Log a
/// routine's.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart' as api;
import '../auth/auth.dart';
import '../offline/write_queue.dart';
import '../settings/preferences.dart';
import '../today/today_data.dart' show clockTime;
import '../time_zone.dart';
import '../train/train_data.dart' show isoDate, trainProvider;

/// The icon tile of an entry: its icon and its domain's colours.
enum InboxIcon {
  /// A strength session to name: the dumbbell in `muscle`.
  routine,

  /// A change to the plan: the runner in `strain`.
  plan,

  /// The morning recovery: the heart in `recovery`.
  recovery,

  /// A sleep insight: the moon in `sleep`.
  sleep,

  /// Something to fix soon, such as a Garmin key expiring: the alert in `state-mid`.
  warning,

  /// A sync that keeps failing: the sync arrows in `ink-muted`.
  sync,
}

/// A routine offered on a "which routine?" entry. [routineId] is null for "Other", which opens Log a routine.
@immutable
class InboxChoice {
  const InboxChoice(this.label, {this.routineId});

  final String label;
  final String? routineId;

  @override
  bool operator ==(Object other) =>
      other is InboxChoice &&
      other.label == label &&
      other.routineId == routineId;

  @override
  int get hashCode => Object.hash(label, routineId);
}

/// One notification, worded.
@immutable
class InboxEntry {
  const InboxEntry({
    required this.id,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.time,
    this.unread = false,
    this.target,
    this.sessionId,
    this.choices = const [],
    this.answered,
  });

  final String id;
  final InboxIcon icon;
  final String title;
  final String subtitle;

  /// "7:05 pm" today and yesterday, "Mon" in the last week, "12 Dec" before.
  final String time;
  final bool unread;

  /// The app route a tap opens, or null when a tap only marks it read.
  final String? target;

  /// The strength session a "which routine?" entry asks about.
  final String? sessionId;

  /// The routines to pick from, then "Other": empty unless the session still has no routine.
  final List<InboxChoice> choices;

  /// "Logged as Legs A", once the session has its routine.
  final String? answered;
}

/// A day's entries under its overline: Today, Yesterday or Earlier.
@immutable
class InboxGroup {
  const InboxGroup(this.title, this.entries);

  final String title;
  final List<InboxEntry> entries;
}

@immutable
class InboxView {
  const InboxView({required this.groups, this.hasMore = false});

  final List<InboxGroup> groups;

  /// Whether older notifications are left to load.
  final bool hasMore;

  bool get isEmpty => groups.isEmpty;
  bool get unread => groups.any((g) => g.entries.any((e) => e.unread));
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

/// The session a "which routine?" notification asks about, from its target (`/train/log?session=<id>`).
String? sessionIdOf(String? target) {
  if (target == null) return null;
  final uri = Uri.tryParse(target);
  return uri?.queryParameters['session'];
}

/// The inbox, worded: [notifications] newest first, grouped by the phone's local day against [now]. [sessions] are
/// the strength sessions the "which routine?" ones ask about, by id, and [picked] the routines picked here that the
/// server may not have yet (session id → routine name).
InboxView inboxView(
  List<api.Notification> notifications,
  DateTime now, {
  Map<String, api.StrengthSession> sessions = const {},
  Map<String, String> picked = const {},
  bool clock12h = false,
  bool hasMore = false,
}) {
  final local = now.toLocal();
  final today = DateTime(local.year, local.month, local.day);
  final yesterday = DateTime(local.year, local.month, local.day - 1);
  final weekAgo = DateTime(local.year, local.month, local.day - 6);
  final groups = <String, List<InboxEntry>>{};
  for (final n in notifications) {
    final at = n.createdAt.toLocal();
    final day = DateTime(at.year, at.month, at.day);
    final group = day == today
        ? 'Today'
        : day == yesterday
        ? 'Yesterday'
        : 'Earlier';
    final time = group != 'Earlier'
        ? clockTime(at, clock12h: clock12h)
        : day.isBefore(weekAgo)
        ? '${at.day} ${_months[at.month - 1]}'
        : _weekdays[at.weekday - 1];
    groups.putIfAbsent(group, () => []).add(_entry(n, time, sessions, picked));
  }
  return InboxView(
    groups: [
      for (final title in ['Today', 'Yesterday', 'Earlier'])
        if (groups[title] case final entries?) InboxGroup(title, entries),
    ],
    hasMore: hasMore,
  );
}

InboxEntry _entry(
  api.Notification n,
  String time,
  Map<String, api.StrengthSession> sessions,
  Map<String, String> picked,
) {
  final unread = n.openedAt == null;
  switch (n.kind) {
    case api.NotificationKind.whichRoutine:
      final sessionId = sessionIdOf(n.target);
      final session = sessions[sessionId];
      final routine = picked[sessionId] ?? session?.routine?.name;
      return InboxEntry(
        id: n.id,
        icon: InboxIcon.routine,
        // The server's title is the session ("Strength session 6:10–7:02 pm"); the question leads, as the card has it.
        title: 'Which routine?',
        subtitle: n.title,
        time: time,
        unread: unread,
        target: n.target,
        sessionId: sessionId,
        answered: routine == null ? null : 'Logged as $routine',
        choices: routine != null || session == null
            ? const []
            : [
                for (final s in session.suggestions)
                  InboxChoice(s.name, routineId: s.id),
                const InboxChoice('Other'),
              ],
      );
    case api.NotificationKind.morningRecovery:
      return InboxEntry(
        id: n.id,
        icon: InboxIcon.recovery,
        title: n.title,
        subtitle: n.body,
        time: time,
        unread: unread,
        target: n.target,
      );
    case api.NotificationKind.garmin:
      return InboxEntry(
        id: n.id,
        icon: InboxIcon.warning,
        title: n.title,
        subtitle: n.body,
        time: time,
        unread: unread,
        target: n.target,
      );
  }
}

/// What the inbox has loaded: the notifications so far, newest first, and what it knows about their sessions.
@immutable
class InboxData {
  const InboxData({
    required this.notifications,
    this.nextBefore,
    this.sessions = const {},
    this.picked = const {},
  });

  final List<api.Notification> notifications;

  /// The `before` of the next page, or null on the last.
  final String? nextBefore;
  final Map<String, api.StrengthSession> sessions;
  final Map<String, String> picked;

  InboxData copyWith({
    List<api.Notification>? notifications,
    String? Function()? nextBefore,
    Map<String, api.StrengthSession>? sessions,
    Map<String, String>? picked,
  }) => InboxData(
    notifications: notifications ?? this.notifications,
    nextBefore: nextBefore != null ? nextBefore() : this.nextBefore,
    sessions: sessions ?? this.sessions,
    picked: picked ?? this.picked,
  );
}

/// How many notifications a page asks for.
const inboxPageSize = 50;

final inboxProvider =
    AsyncNotifierProvider.autoDispose<InboxController, InboxData>(
      InboxController.new,
    );

/// Whether any of the newest notifications is unread: the dot on Today's bell. False when the server can't say.
final inboxUnreadProvider = FutureProvider.autoDispose<bool>((ref) async {
  try {
    final page = await ref
        .watch(apiProvider)
        .listNotifications(limit: inboxPageSize);
    return page.notifications.any((n) => n.openedAt == null);
  } on Object {
    return false;
  }
});

class InboxController extends AsyncNotifier<InboxData> {
  bool _loadingMore = false;

  api.PulseApi get _api => ref.read(apiProvider);

  @override
  Future<InboxData> build() async {
    final page = await ref
        .watch(apiProvider)
        .listNotifications(limit: inboxPageSize);
    return InboxData(
      notifications: page.notifications,
      nextBefore: page.nextBefore,
      sessions: await _sessions(page.notifications),
    );
  }

  /// The strength sessions the "which routine?" notifications among [notifications] ask about, by id. Empty when
  /// there are none or the server can't say: the entries then open Log a routine instead of answering in place.
  Future<Map<String, api.StrengthSession>> _sessions(
    List<api.Notification> notifications,
  ) async {
    final asking = [
      for (final n in notifications)
        if (n.kind == api.NotificationKind.whichRoutine &&
            sessionIdOf(n.target) != null)
          n,
    ];
    if (asking.isEmpty) return const {};
    final now = ref.read(clockProvider)();
    final earliest = asking
        .map((n) => n.createdAt.toLocal())
        .reduce((a, b) => a.isBefore(b) ? a : b);
    // A session ends before it is asked about; a day earlier covers one that ran over midnight. The server answers
    // at most 92 days, and keeps notifications 90.
    final oldest = now.subtract(const Duration(days: 91));
    var from = earliest.subtract(const Duration(days: 1));
    if (from.isBefore(oldest)) from = oldest;
    try {
      final list = await _api.listStrengthSessions(
        from: isoDate(from),
        to: isoDate(now),
        timeZone: await ref.read(timeZoneProvider).at(now),
      );
      return {for (final s in list.sessions) s.id: s};
    } on Object {
      return const {};
    }
  }

  /// Loads the next page, if there is one and none is loading.
  Future<void> loadMore() async {
    final data = state.value;
    final before = data?.nextBefore;
    if (data == null || before == null || _loadingMore) return;
    _loadingMore = true;
    try {
      final page = await _api.listNotifications(
        before: before,
        limit: inboxPageSize,
      );
      final sessions = await _sessions(page.notifications);
      final current = state.value ?? data;
      state = AsyncData(
        current.copyWith(
          notifications: [...current.notifications, ...page.notifications],
          nextBefore: () => page.nextBefore,
          sessions: {...current.sessions, ...sessions},
        ),
      );
    } on Object {
      // Offline or a server error: the next scroll to the end tries again.
    } finally {
      _loadingMore = false;
    }
  }

  void _markOpenedHere(Set<String> ids) {
    final data = state.value;
    if (data == null) return;
    final now = ref.read(clockProvider)();
    state = AsyncData(
      data.copyWith(
        notifications: [
          for (final n in data.notifications)
            if (ids.contains(n.id) && n.openedAt == null)
              api.Notification(
                id: n.id,
                kind: n.kind,
                title: n.title,
                body: n.body,
                target: n.target,
                createdAt: n.createdAt,
                openedAt: now,
              )
            else
              n,
        ],
      ),
    );
  }

  /// Marks the notification [id] read, here and on the server. Offline it stays unread on the server, which only
  /// means another device may still raise it.
  Future<void> open(String id) => _open({id});

  /// Marks every loaded notification read.
  Future<void> markAllRead() => _open({
    for (final n in state.value?.notifications ?? const <api.Notification>[])
      if (n.openedAt == null) n.id,
  });

  Future<void> _open(Set<String> ids) async {
    final unread = {
      for (final n in state.value?.notifications ?? const <api.Notification>[])
        if (ids.contains(n.id) && n.openedAt == null) n.id,
    };
    if (unread.isEmpty) return;
    _markOpenedHere(unread);
    await Future.wait([
      for (final id in unread)
        _api.markNotificationOpened(id).then<void>((_) {}, onError: (_) {}),
    ]);
    ref.invalidate(inboxUnreadProvider);
  }

  /// Answers the "which routine?" notification [id] about [sessionId] with [routine]: the pick goes through the
  /// write queue, the entry shows it at once and is marked read.
  Future<void> pick(String id, String sessionId, InboxChoice routine) async {
    final routineId = routine.routineId;
    if (routineId == null) return;
    final zone = await ref.read(timeZoneProvider).at(ref.read(clockProvider)());
    await ref
        .read(writeQueueProvider)
        .enqueue(
          'PUT',
          '/api/v1/strength-sessions/${Uri.encodeComponent(sessionId)}/routine',
          body: api.StrengthRoutinePick(
            routineId: routineId,
            timeZone: zone,
          ).toJson(),
        );
    final data = state.value;
    if (data != null) {
      state = AsyncData(
        data.copyWith(picked: {...data.picked, sessionId: routine.label}),
      );
    }
    ref.invalidate(trainProvider);
    await open(id);
  }
}

/// The inbox's view, worded in the user's clock.
final inboxViewProvider = Provider.autoDispose<AsyncValue<InboxView>>((ref) {
  final data = ref.watch(inboxProvider);
  final units = ref.watch(unitSettingsProvider);
  // Wait for the clock setting, so the times don't change under the reader.
  if (!units.hasValue && !units.hasError) return const AsyncLoading();
  final clock12h = units.value?.clock12h ?? false;
  final now = ref.watch(clockProvider)();
  return data.whenData(
    (d) => inboxView(
      d.notifications,
      now,
      sessions: d.sessions,
      picked: d.picked,
      clock12h: clock12h,
      hasMore: d.nextBefore != null,
    ),
  );
});
