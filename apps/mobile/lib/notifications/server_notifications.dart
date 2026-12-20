/// The server's notifications, raised on this phone ([notifications.md](../../../../docs/pulse/notifications.md)):
/// there is no push service. After each upload (the background task and every app open) the app asks `pulse-api`
/// for what this device hasn't shown yet, raises each as a local notification and tells the server it did, so no
/// notification shows twice. The server holds them back during the quiet hours and leaves out the types turned off.
///
/// A notification carries its title and text, and a payload of its id and the route a tap opens: never a health
/// value. A tap tells the server it was opened and opens that route.
library;

import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api.g.dart' as api;
import '../api/api_client.dart';
import '../auth/auth.dart';
import '../storage/isolate_lock.dart';
import '../storage/json_store.dart';
import 'routine_prompts.dart';

/// A button on a notification. Tapping it runs in the background, without opening the app.
@immutable
class NotificationAction {
  const NotificationAction({required this.id, required this.label});

  /// What the tap reports back: never a health value.
  final String id;
  final String label;
}

/// Raises notifications on this phone, and reports the ones the user taps.
abstract interface class LocalNotifier {
  /// Shows a notification. [id] replaces an earlier one with the same id. [actions] are shown only where
  /// [supportsActions]; a tap on one goes to [routineActionHandler].
  Future<void> show({
    required int id,
    required String title,
    required String body,
    required String payload,
    List<NotificationAction> actions = const [],
  });

  /// Whether a tap on a notification's action is answered without opening the app.
  bool get supportsActions;

  /// The payloads of notifications the user taps while the app runs.
  Stream<String> get taps;

  /// The payload of the notification that launched the app, if one did.
  Future<String?> launchPayload();

  /// Asks the phone to let Pulse raise notifications (Android 13 and later). True when allowed.
  Future<bool> requestPermission();
}

/// [LocalNotifier] on `flutter_local_notifications`, one Android channel for the server's notifications.
class PluginLocalNotifier implements LocalNotifier {
  PluginLocalNotifier([FlutterLocalNotificationsPlugin? plugin])
    : _plugin = plugin ?? FlutterLocalNotificationsPlugin();

  final FlutterLocalNotificationsPlugin _plugin;
  final _taps = StreamController<String>.broadcast();
  Future<bool>? _ready;

  static AndroidNotificationDetails _channel(
    List<NotificationAction> actions,
  ) => AndroidNotificationDetails(
    'pulse.updates',
    'Pulse updates',
    channelDescription:
        'Morning recovery, Garmin problems and questions about your training',
    importance: Importance.defaultImportance,
    priority: Priority.defaultPriority,
    actions: [
      for (final a in actions)
        // Answered in the background (routineActionHandler); the notification goes once tapped.
        AndroidNotificationAction(a.id, a.label),
    ],
  );

  /// Initialises the plugin once. Permission is asked separately ([requestPermission]), never on start.
  Future<bool> _init() => _ready ??= _plugin
      .initialize(
        settings: const InitializationSettings(
          android: AndroidInitializationSettings('@mipmap/ic_launcher'),
          iOS: DarwinInitializationSettings(
            requestAlertPermission: false,
            requestBadgePermission: false,
            requestSoundPermission: false,
          ),
        ),
        onDidReceiveNotificationResponse: (response) {
          final payload = response.payload;
          if (payload != null) _taps.add(payload);
        },
        onDidReceiveBackgroundNotificationResponse: routineActionHandler,
      )
      .then((ok) => ok ?? false)
      .onError<Object>((_, _) => false);

  @override
  Future<void> show({
    required int id,
    required String title,
    required String body,
    required String payload,
    List<NotificationAction> actions = const [],
  }) async {
    if (!await _init()) return;
    await _plugin.show(
      id: id,
      title: title,
      body: body,
      notificationDetails: NotificationDetails(
        android: _channel(supportsActions ? actions : const []),
        iOS: const DarwinNotificationDetails(),
      ),
      payload: payload,
    );
  }

  @override
  bool get supportsActions => routineActionsSupported;

  @override
  Stream<String> get taps {
    unawaited(_init());
    return _taps.stream;
  }

  @override
  Future<String?> launchPayload() async {
    if (!await _init()) return null;
    try {
      final details = await _plugin.getNotificationAppLaunchDetails();
      return details?.didNotificationLaunchApp == true
          ? details!.notificationResponse?.payload
          : null;
    } on Object {
      return null;
    }
  }

  @override
  Future<bool> requestPermission() async {
    if (!await _init()) return false;
    try {
      final android = _plugin
          .resolvePlatformSpecificImplementation<
            AndroidFlutterLocalNotificationsPlugin
          >();
      if (android != null) {
        return await android.requestNotificationsPermission() ?? false;
      }
      final ios = _plugin
          .resolvePlatformSpecificImplementation<
            IOSFlutterLocalNotificationsPlugin
          >();
      return await ios?.requestPermissions(
            alert: true,
            badge: false,
            sound: true,
          ) ??
          false;
    } on Object {
      return false;
    }
  }
}

final localNotifierProvider = Provider<LocalNotifier>(
  (ref) => PluginLocalNotifier(),
);

/// Held while the pending notifications are fetched and shown, so the app and the background task never show the
/// same one.
final serverNotificationsLockProvider = Provider<IsolateLock>(
  (ref) => NamedIsolateLock('pulse.server_notifications'),
);

final serverNotificationsProvider = Provider<ServerNotifications>(
  (ref) => ServerNotifications(
    api: ref.watch(apiProvider),
    notifier: ref.watch(localNotifierProvider),
    lock: ref.watch(serverNotificationsLockProvider),
    store: ref.watch(jsonStoreProvider),
    now: ref.watch(clockProvider),
  ),
);

/// What a tapped notification carries: its id on the server, if it came from there, and the route it opens.
@immutable
class NotificationPayload {
  const NotificationPayload(String this.id, this.target);

  /// A notification the phone raised itself, which only opens [target].
  const NotificationPayload.route(this.target) : id = null;

  final String? id;

  /// The app route a tap opens, `/` when the notification names none.
  final String target;

  String encode() => jsonEncode({'id': ?id, 'target': target});

  /// The payload of a notification Pulse raised, or null for anything else.
  static NotificationPayload? decode(String payload) {
    try {
      final json = jsonDecode(payload);
      if (json is Map && json['target'] is String) {
        final id = json['id'];
        if (id != null && id is! String) return null;
        final raw = json['target'] as String;
        // Only the app's own routes.
        final target = raw.startsWith('/') && !raw.startsWith('//') ? raw : '/';
        return id is String
            ? NotificationPayload(id, target)
            : NotificationPayload.route(target);
      }
    } on FormatException {
      // Not one of Pulse's.
    }
    return null;
  }
}

class ServerNotifications {
  ServerNotifications({
    required this._api,
    required this._notifier,
    required this._lock,
    required this._store,
    required this._now,
  });

  final api.PulseApi _api;
  final LocalNotifier _notifier;
  final IsolateLock _lock;
  final JsonStore _store;
  final DateTime Function() _now;

  /// The [JsonStore] key under which the phone records that it asked for permission once.
  static const askedKey = 'notification_permission_asked';

  /// Fetches what this device hasn't shown, shows it and tells the server. Returns how many it showed. Never throws:
  /// offline, signed out or a server error just leave them for the next upload.
  Future<int> deliver() async {
    try {
      return await _lock.tryRun(_deliver) ?? 0;
    } on Object {
      return 0;
    }
  }

  Future<int> _deliver() async {
    final api.PendingNotifications pending;
    try {
      pending = await _api.listPendingNotifications(
        utcOffsetMin: _now().timeZoneOffset.inMinutes,
      );
    } on NetworkException {
      return 0;
    } on NotSignedInException {
      return 0;
    } on SessionExpiredException {
      return 0;
    } on ApiException {
      return 0;
    }
    final shown = <String>[];
    for (final n in pending.notifications) {
      try {
        await _notifier.show(
          id: notificationId(n.id),
          title: n.title,
          body: n.body,
          payload: NotificationPayload(n.id, n.target ?? '/').encode(),
        );
        shown.add(n.id);
      } on Object {
        // Not shown: the server keeps it pending for the next run.
      }
    }
    if (shown.isNotEmpty) {
      try {
        await _api.markNotificationsDelivered(
          api.DeliveredNotifications(ids: shown),
        );
      } on Object {
        // The server didn't hear: the same ones come back, and replace these on the phone (same ids).
      }
    }
    return shown.length;
  }

  /// The user tapped a notification: tells the server it was opened, and returns the route to open, or null when
  /// the payload isn't one of Pulse's.
  Future<String?> open(String payload) async {
    final decoded = NotificationPayload.decode(payload);
    if (decoded == null) return null;
    if (decoded.id case final id?) {
      try {
        await _api.markNotificationOpened(id);
      } on Object {
        // Opened offline: it stays pending on the other devices, which is harmless.
      }
    }
    return decoded.target;
  }

  /// Asks the phone to let Pulse raise notifications, once per install, after signing in.
  Future<void> askPermissionOnce() async {
    if (await _store.read(askedKey) == true) return;
    await _store.write(askedKey, true);
    await _notifier.requestPermission();
  }

  /// A notification id on the phone for the server's [id]: the same every time, so showing it again replaces it.
  static int notificationId(String id) {
    // FNV-1a, 31 bits: Android ids are 32-bit signed ints.
    var hash = 0x811c9dc5;
    for (final unit in utf8.encode(id)) {
      hash ^= unit;
      hash = (hash * 0x01000193) & 0xffffffff;
    }
    return hash & 0x7fffffff;
  }
}
