/// "Strength session 6:10–7:02 pm. Which routine?", raised on the phone ([notifications.md](../../../../docs/pulse/notifications.md),
/// [data-sources.md, "Strength workouts"](../../../../docs/pulse/data-sources.md#strength-workouts-macrofactor-workouts)).
///
/// When the upload ([HealthSync]) sends a workout from the phone's health store that ended in the last
/// [RoutinePrompts.window], it is noted ([RoutinePrompts.noteUploaded]). After the upload, [RoutinePrompts.prompt] asks
/// `pulse-api` for the strength sessions around it: a session the workout is part of that has no routine yet (its
/// title doesn't name one, and nobody picked one) raises a notification with its likeliest routines as actions. A
/// workout that isn't strength, or whose session already has its routine, raises nothing. Each recording is asked
/// about once, the "which routine?" setting turns the prompt off, and during the quiet hours it waits for them to end.
///
/// Tapping an action picks that routine without opening the app ([RoutinePrompts.answer], run by
/// [routineActionHandler] in a background isolate). The pick is kept on the phone until the server has it, so one
/// made offline is sent after the next upload.
///
/// The phone keeps only what it needs for this: the recordings' ids and, until each is asked about (at most
/// [RoutinePrompts.window]), when they started and ended. A notification's payload is the recording's id; its
/// actions are the routines' ids and names. No health value ever goes into either.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io' show Platform;
import 'dart:math' as math;
import 'dart:ui' show DartPluginRegistrant;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show WidgetsFlutterBinding;
import 'package:flutter_local_notifications/flutter_local_notifications.dart'
    show NotificationResponse;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;

import '../api/api.g.dart' as api;
import '../api/api_client.dart' show ApiException;
import '../auth/auth.dart';
import '../settings/preferences.dart';
import '../storage/isolate_lock.dart';
import '../storage/json_store.dart';
import '../time_zone.dart';
import 'server_notifications.dart';

/// Held while the prompts' state on the phone (the workouts waiting, the recordings asked about, the picks not sent
/// yet) is read or changed, by the app, the background upload and the actions' isolate.
final routinePromptsLockProvider = Provider<IsolateLock>(
  (ref) => NamedIsolateLock('pulse.routine_prompts'),
);

final routinePromptsProvider = Provider<RoutinePrompts>((ref) {
  final auth = ref.read(authProvider.notifier);
  final now = ref.watch(clockProvider);
  final zone = ref.watch(timeZoneProvider);
  return RoutinePrompts(
    api: ref.watch(apiProvider),
    notifier: ref.watch(localNotifierProvider),
    lock: ref.watch(routinePromptsLockProvider),
    store: ref.watch(jsonStoreProvider),
    now: now,
    timeZone: () => zone.at(now()),
    accountId: () async => (await auth.current()).account?.id,
  );
});

/// The entry point of a tapped action ("Push A") on a "which routine?" notification, in a background isolate: the
/// app may not be running. Registered with the plugin by [PluginLocalNotifier].
@pragma('vm:entry-point')
void routineActionHandler(NotificationResponse response) {
  WidgetsFlutterBinding.ensureInitialized();
  DartPluginRegistrant.ensureInitialized();
  unawaited(runRoutineAction(response.payload, response.actionId));
}

/// Answers one tapped action with its own providers. Returns whether the pick reached the server.
Future<bool> runRoutineAction(
  String? payload,
  String? actionId, {
  List<Override> overrides = const [],
}) async {
  if (payload == null || actionId == null) return false;
  final container = ProviderContainer(overrides: overrides);
  try {
    return await container
        .read(routinePromptsProvider)
        .answer(payload, actionId);
  } on Object {
    return false;
  } finally {
    container.dispose();
  }
}

/// What a "which routine?" notification carries: the recording it asks about, as `<source>:<record id>`.
@immutable
class RoutinePromptPayload {
  const RoutinePromptPayload(this.recording);

  final String recording;

  static const _field = 'which_routine';

  String encode() => jsonEncode({_field: recording});

  /// The payload of a "which routine?" notification, or null for anything else.
  static RoutinePromptPayload? decode(String payload) {
    try {
      final json = jsonDecode(payload);
      if (json is Map && json[_field] is String) {
        return RoutinePromptPayload(json[_field] as String);
      }
    } on FormatException {
      // Not one of these.
    }
    return null;
  }
}

class RoutinePrompts {
  RoutinePrompts({
    required this._api,
    required this._notifier,
    required this._lock,
    required this._store,
    required this._now,
    required this._timeZone,
    required this._accountId,
    math.Random? random,
  }) : _random = random ?? math.Random.secure();

  /// The [JsonStore] key: the workouts waiting to be asked about, the recordings already asked about, and the picks
  /// not sent yet.
  static const stateKey = 'routine_prompts';

  /// How recent a workout must be to be asked about: the first upload reads a month back, and a prompt about last
  /// week's session would only be noise. A workout waiting through the quiet hours is dropped after this too.
  static const window = Duration(hours: 24);

  /// How many asked-about recordings are remembered, so an edited workout, uploaded again, isn't asked about twice.
  static const maxAsked = 200;

  /// How long the lock is waited for by the upload and by an action.
  static const lockTimeout = Duration(seconds: 30);

  final api.PulseApi _api;
  final LocalNotifier _notifier;
  final IsolateLock _lock;
  final JsonStore _store;
  final DateTime Function() _now;

  /// The zone a pick is sent with ([AppTimeZone.at]), which places the session on its local date.
  final Future<String?> Function() _timeZone;
  final Future<String?> Function() _accountId;
  final math.Random _random;

  /// Notes the recent workouts of a page the upload just sent from [source]. Never throws: a workout missed here is
  /// only a notification missed.
  Future<void> noteUploaded(
    api.HealthSource source,
    List<Map<String, dynamic>> samples,
  ) async {
    try {
      final now = _now().toUtc();
      final found = <_Waiting>[];
      for (final s in samples) {
        if (s['kind'] != 'workout') continue;
        final id = s['record_id'];
        final start = DateTime.tryParse(s['start'] as String? ?? '')?.toUtc();
        if (id is! String || start == null) continue;
        final end =
            DateTime.tryParse(s['end'] as String? ?? '')?.toUtc() ?? start;
        final offset = s['utc_offset_min'];
        if (now.difference(end) > window || end.isAfter(now.add(window))) {
          continue;
        }
        found.add(
          _Waiting(
            recording: '${source.value}:$id',
            start: start,
            end: end,
            offsetMin: offset is int ? offset : 0,
          ),
        );
      }
      if (found.isEmpty) return;
      final account = await _accountId();
      if (account == null) return;
      await _lock.run(() async {
        final state = await _load(account);
        for (final w in found) {
          if (state.asked.contains(w.recording)) continue;
          state.waiting
            ..removeWhere((o) => o.recording == w.recording)
            ..add(w);
        }
        await _save(state);
      }, timeout: lockTimeout);
    } on Object {
      // Missed.
    }
  }

  /// Sends the picks not sent yet, then asks about the workouts waiting. Returns how many notifications it raised.
  /// Never throws: offline or a server error leave the workouts waiting for the next upload.
  Future<int> prompt() async {
    try {
      return await _lock.tryRun(_prompt) ?? 0;
    } on Object {
      return 0;
    }
  }

  Future<int> _prompt() async {
    final account = await _accountId();
    if (account == null) return 0;
    final state = await _load(account);
    await _sendPicks(state);

    final now = _now().toUtc();
    state.waiting.removeWhere((w) => now.difference(w.end) > window);
    if (state.waiting.isEmpty) return _done(state, 0);
    // The actions are the only way to answer for now: without them the prompt would ask a question nobody can answer.
    if (!_notifier.supportsActions) {
      state.waiting.clear();
      return _done(state, 0);
    }
    final settings = await _settings(account);
    if (!settings.whichRoutine) {
      state.waiting.clear();
      return _done(state, 0);
    }
    if (_quiet(settings, _now())) return _done(state, 0);

    // The local dates around every workout waiting, a day either side whatever each one's offset.
    final first = state.waiting
        .map((w) => _local(w.start, w.offsetMin))
        .reduce(_min)
        .subtract(const Duration(days: 1));
    final last = state.waiting
        .map((w) => _local(w.end, w.offsetMin))
        .reduce(_max)
        .add(const Duration(days: 1));
    final List<api.StrengthSession> sessions;
    try {
      sessions = (await _api.listStrengthSessions(
        from: _date(first),
        to: _date(last),
      )).sessions;
    } on Object {
      return _done(state, 0);
    }
    final clock12h = UnitSettings.fromJson(
      await _store.read(UnitSettingsController.key),
    ).clock12h;
    var shown = 0;
    for (final w in [...state.waiting]) {
      state.waiting.remove(w);
      final session = _sessionOf(w, sessions);
      // Not strength, already linked by its title or picked, or no routines to choose from.
      if (session == null ||
          session.routine != null ||
          session.suggestions.isEmpty) {
        continue;
      }
      final start = session.startAt.toUtc();
      final end = start.add(
        Duration(milliseconds: (session.durationS * 1000).round()),
      );
      try {
        await _notifier.show(
          id: notificationId(w.recording),
          title:
              'Strength session ${timeRange(_local(start, w.offsetMin), _local(end, w.offsetMin), clock12h: clock12h)}',
          body: 'Which routine?',
          payload: RoutinePromptPayload(w.recording).encode(),
          actions: [
            for (final r in session.suggestions)
              NotificationAction(id: r.id, label: r.name),
          ],
        );
        shown++;
      } on Object {
        // Not shown; asked about all the same, so a phone that refuses notifications isn't asked again and again.
      }
      _markAsked(state, w.recording);
    }
    return _done(state, shown);
  }

  /// The user tapped [routineId] on the notification with [payload]: keeps the pick on the phone, then sends it.
  /// Returns whether the server has it.
  Future<bool> answer(String payload, String routineId) async {
    final decoded = RoutinePromptPayload.decode(payload);
    if (decoded == null) return false;
    final account = await _accountId();
    if (account == null) return false;
    return _lock.run(() async {
      final state = await _load(account);
      state.picks
        ..removeWhere((p) => p.recording == decoded.recording)
        ..add(
          _Pick(
            recording: decoded.recording,
            routineId: routineId,
            key: _newKey(),
          ),
        );
      _markAsked(state, decoded.recording);
      await _save(state);
      await _sendPicks(state);
      await _save(state);
      return !state.picks.any((p) => p.recording == decoded.recording);
    }, timeout: lockTimeout);
  }

  /// Sends each pick not sent yet, oldest first, and keeps the ones that can't be sent now.
  Future<void> _sendPicks(_State state) async {
    for (final pick in [...state.picks]) {
      try {
        await _api.pickStrengthSessionRoutine(
          pick.recording,
          api.StrengthRoutinePick(
            routineId: pick.routineId,
            timeZone: await _timeZone(),
          ),
          idempotencyKey: pick.key,
        );
        state.picks.remove(pick);
      } on ApiException catch (e) {
        if (e.isTransient) return;
        // Refused for good (the routine or the session was deleted): nothing to retry.
        state.picks.remove(pick);
      } on Object {
        return; // Offline or signed out: sent next time.
      }
    }
  }

  static api.StrengthSession? _sessionOf(
    _Waiting w,
    List<api.StrengthSession> sessions,
  ) {
    api.StrengthSession? best;
    var bestOverlap = -1;
    for (final s in sessions) {
      final start = s.startAt.toUtc();
      final end = start.add(
        Duration(milliseconds: (s.durationS * 1000).round()),
      );
      final from = start.isAfter(w.start) ? start : w.start;
      final to = end.isBefore(w.end) ? end : w.end;
      final overlap = to.difference(from).inMilliseconds;
      // An instant workout is part of the session it falls in.
      if (overlap < 0 || (overlap == 0 && w.start != w.end)) continue;
      if (overlap > bestOverlap) {
        best = s;
        bestOverlap = overlap;
      }
    }
    return best;
  }

  void _markAsked(_State state, String recording) {
    state.asked
      ..remove(recording)
      ..add(recording);
    if (state.asked.length > maxAsked) {
      state.asked.removeRange(0, state.asked.length - maxAsked);
    }
  }

  Future<int> _done(_State state, int shown) async {
    await _save(state);
    return shown;
  }

  /// The account's settings: the phone's copy when it holds a change the server hasn't heard of, else the server's,
  /// else the copy.
  Future<NotificationSettings> _settings(String account) async {
    final stored = await _store.read(NotificationSettingsController.key);
    final mine =
        stored is Map &&
        stored[NotificationSettingsController.accountField] == account;
    if (mine && stored[NotificationSettingsController.unsentField] == true) {
      return NotificationSettings.fromJson(stored);
    }
    try {
      return NotificationSettings.fromApi(await _api.getNotificationSettings());
    } on Object {
      return mine
          ? NotificationSettings.fromJson(stored)
          : const NotificationSettings();
    }
  }

  /// Whether [at] (the phone's local time) is in the quiet hours.
  static bool _quiet(NotificationSettings s, DateTime at) {
    if (!s.quietHours) return false;
    final from = s.quietFrom.hour * 60 + s.quietFrom.minute;
    final to = s.quietTo.hour * 60 + s.quietTo.minute;
    final now = at.hour * 60 + at.minute;
    if (from == to) return false;
    return from < to ? now >= from && now < to : now >= from || now < to;
  }

  /// "6:10–7:02 pm", "11:40 am–12:30 pm" or "18:10–19:02", from two local times.
  static String timeRange(
    DateTime start,
    DateTime end, {
    required bool clock12h,
  }) {
    String hm(DateTime t, {bool suffix = true}) {
      final m = t.minute.toString().padLeft(2, '0');
      if (!clock12h) return '${t.hour.toString().padLeft(2, '0')}:$m';
      final h = t.hour % 12 == 0 ? 12 : t.hour % 12;
      return suffix ? '$h:$m ${t.hour < 12 ? 'am' : 'pm'}' : '$h:$m';
    }

    final sameHalf = (start.hour < 12) == (end.hour < 12);
    return '${hm(start, suffix: !sameHalf)}–${hm(end)}';
  }

  /// The id of the notification about [recording]: the same every time, and apart from the server's notifications'.
  static int notificationId(String recording) =>
      ServerNotifications.notificationId('which_routine:$recording');

  /// [instant] at [offsetMin], as a [DateTime] whose fields are the local ones.
  static DateTime _local(DateTime instant, int offsetMin) =>
      instant.toUtc().add(Duration(minutes: offsetMin));

  static String _date(DateTime local) =>
      '${local.year.toString().padLeft(4, '0')}-${local.month.toString().padLeft(2, '0')}-${local.day.toString().padLeft(2, '0')}';

  static DateTime _min(DateTime a, DateTime b) => a.isBefore(b) ? a : b;
  static DateTime _max(DateTime a, DateTime b) => a.isAfter(b) ? a : b;

  String _newKey() => List.generate(
    16,
    (_) => _random.nextInt(256).toRadixString(16).padLeft(2, '0'),
  ).join();

  Future<_State> _load(String account) async {
    final raw = await _store.read(stateKey);
    if (raw is Map && raw['account_id'] == account) {
      return _State.fromJson(account, raw);
    }
    // Another account's state (or none): this account starts afresh.
    return _State(account, [], [], []);
  }

  Future<void> _save(_State state) => _store.write(stateKey, state.toJson());

  /// Forgets everything, when the account signs out.
  Future<void> forget() => _store.write(stateKey, null);
}

/// A recent workout the upload sent, waiting to be asked about.
class _Waiting {
  _Waiting({
    required this.recording,
    required this.start,
    required this.end,
    required this.offsetMin,
  });

  final String recording;
  final DateTime start;
  final DateTime end;
  final int offsetMin;

  static _Waiting? fromJson(Object? json) {
    if (json is! Map) return null;
    final recording = json['recording'];
    final start = DateTime.tryParse(json['start'] as String? ?? '');
    final end = DateTime.tryParse(json['end'] as String? ?? '');
    final offset = json['offset_min'];
    if (recording is! String || start == null || end == null) return null;
    return _Waiting(
      recording: recording,
      start: start.toUtc(),
      end: end.toUtc(),
      offsetMin: offset is int ? offset : 0,
    );
  }

  Map<String, Object?> toJson() => {
    'recording': recording,
    'start': start.toIso8601String(),
    'end': end.toIso8601String(),
    'offset_min': offsetMin,
  };
}

/// A routine picked from a notification, not on the server yet.
class _Pick {
  _Pick({required this.recording, required this.routineId, required this.key});

  final String recording;
  final String routineId;

  /// The pick's `Idempotency-Key`, sent with every attempt.
  final String key;

  static _Pick? fromJson(Object? json) {
    if (json is! Map) return null;
    final recording = json['recording'];
    final routine = json['routine_id'];
    final key = json['key'];
    if (recording is! String || routine is! String || key is! String) {
      return null;
    }
    return _Pick(recording: recording, routineId: routine, key: key);
  }

  Map<String, Object?> toJson() => {
    'recording': recording,
    'routine_id': routineId,
    'key': key,
  };
}

class _State {
  _State(this.accountId, this.waiting, this.asked, this.picks);

  factory _State.fromJson(String account, Map<dynamic, dynamic> json) {
    List<T> list<T>(Object? raw, T? Function(Object?) parse) => [
      if (raw is List)
        for (final item in raw)
          if (parse(item) case final T value) value,
    ];
    return _State(
      account,
      list(json['waiting'], _Waiting.fromJson),
      list(json['asked'], (v) => v is String ? v : null),
      list(json['picks'], _Pick.fromJson),
    );
  }

  final String accountId;
  final List<_Waiting> waiting;

  /// Oldest first.
  final List<String> asked;
  final List<_Pick> picks;

  Map<String, Object?> toJson() => {
    'account_id': accountId,
    'waiting': [for (final w in waiting) w.toJson()],
    'asked': asked,
    'picks': [for (final p in picks) p.toJson()],
  };
}

/// Whether this platform answers the prompt's actions without opening the app. Android only for now: on iOS a
/// background action needs the plugin registrant set up in `AppDelegate.swift` and checking on the simulators.
bool get routineActionsSupported => !kIsWeb && Platform.isAndroid;
