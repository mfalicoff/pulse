/// The settings on the phone: units, which only change how values are shown and stay on the phone, and which
/// notifications Pulse raises and when. Notifications are raised on the phone
/// ([notifications.md](../../../../docs/pulse/notifications.md)), but the server holds their settings (it raises no
/// notification of a type turned off, and holds them back during the quiet hours), so the phone keeps a copy and
/// sends each change.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart' as api;
import '../auth/auth.dart';

/// A unit choice with a metric and an imperial (or US) side.
enum UnitPair { metric, imperial }

/// The units values are shown in. Pulse stores everything in metric.
@immutable
class UnitSettings {
  const UnitSettings({
    this.distance = UnitPair.metric,
    this.weight = UnitPair.metric,
    this.temperature = UnitPair.metric,
    this.pool = UnitPair.metric,
    this.weekStartsSunday = false,
    this.clock12h = false,
  });

  /// Every row at its imperial (US) choice.
  static const imperial = UnitSettings(
    distance: UnitPair.imperial,
    weight: UnitPair.imperial,
    temperature: UnitPair.imperial,
    pool: UnitPair.imperial,
    weekStartsSunday: true,
    clock12h: true,
  );

  static const metric = UnitSettings();

  /// km or mi.
  final UnitPair distance;

  /// kg or lb.
  final UnitPair weight;

  /// °C or °F.
  final UnitPair temperature;

  /// Metres or yards.
  final UnitPair pool;
  final bool weekStartsSunday;
  final bool clock12h;

  /// Metric, Imperial, or Custom for any other mix.
  UnitSystem get system => this == metric
      ? UnitSystem.metric
      : this == imperial
      ? UnitSystem.imperial
      : UnitSystem.custom;

  UnitSettings copyWith({
    UnitPair? distance,
    UnitPair? weight,
    UnitPair? temperature,
    UnitPair? pool,
    bool? weekStartsSunday,
    bool? clock12h,
  }) => UnitSettings(
    distance: distance ?? this.distance,
    weight: weight ?? this.weight,
    temperature: temperature ?? this.temperature,
    pool: pool ?? this.pool,
    weekStartsSunday: weekStartsSunday ?? this.weekStartsSunday,
    clock12h: clock12h ?? this.clock12h,
  );

  Map<String, Object?> toJson() => {
    'distance': distance.name,
    'weight': weight.name,
    'temperature': temperature.name,
    'pool': pool.name,
    'week_starts_sunday': weekStartsSunday,
    'clock_12h': clock12h,
  };

  factory UnitSettings.fromJson(Object? json) {
    if (json is! Map) return metric;
    UnitPair pair(Object? v) =>
        v == UnitPair.imperial.name ? UnitPair.imperial : UnitPair.metric;
    return UnitSettings(
      distance: pair(json['distance']),
      weight: pair(json['weight']),
      temperature: pair(json['temperature']),
      pool: pair(json['pool']),
      weekStartsSunday: json['week_starts_sunday'] == true,
      clock12h: json['clock_12h'] == true,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is UnitSettings &&
      other.distance == distance &&
      other.weight == weight &&
      other.temperature == temperature &&
      other.pool == pool &&
      other.weekStartsSunday == weekStartsSunday &&
      other.clock12h == clock12h;

  @override
  int get hashCode => Object.hash(
    distance,
    weight,
    temperature,
    pool,
    weekStartsSunday,
    clock12h,
  );
}

enum UnitSystem {
  metric('Metric'),
  imperial('Imperial'),
  custom('Custom');

  const UnitSystem(this.label);

  final String label;
}

/// The phone's unit settings, kept in the [JsonStore].
final unitSettingsProvider =
    AsyncNotifierProvider<UnitSettingsController, UnitSettings>(
      UnitSettingsController.new,
    );

class UnitSettingsController extends AsyncNotifier<UnitSettings> {
  static const key = 'units';

  @override
  Future<UnitSettings> build() async =>
      UnitSettings.fromJson(await ref.read(jsonStoreProvider).read(key));

  Future<void> set(UnitSettings units) async {
    state = AsyncData(units);
    await ref.read(jsonStoreProvider).write(key, units.toJson());
  }
}

/// Which notifications the phone raises, and its quiet hours.
@immutable
class NotificationSettings {
  const NotificationSettings({
    this.whichRoutine = true,
    this.morningRecovery = true,
    this.checkInReminder = true,
    this.checkInAt = const TimeOfDay(hour: 7, minute: 30),
    this.garmin = true,
    this.quietHours = true,
    this.quietFrom = const TimeOfDay(hour: 22, minute: 0),
    this.quietTo = const TimeOfDay(hour: 6, minute: 30),
  });

  /// "Which routine?" after a strength session that doesn't name one.
  final bool whichRoutine;

  /// The morning recovery score and strain target.
  final bool morningRecovery;
  final bool checkInReminder;
  final TimeOfDay checkInAt;

  /// A Garmin key about to expire, or a sync that keeps failing.
  final bool garmin;
  final bool quietHours;
  final TimeOfDay quietFrom;
  final TimeOfDay quietTo;

  /// How many notification types are on.
  int get enabledCount => [
    whichRoutine,
    morningRecovery,
    checkInReminder,
    garmin,
  ].where((on) => on).length;

  NotificationSettings copyWith({
    bool? whichRoutine,
    bool? morningRecovery,
    bool? checkInReminder,
    TimeOfDay? checkInAt,
    bool? garmin,
    bool? quietHours,
    TimeOfDay? quietFrom,
    TimeOfDay? quietTo,
  }) => NotificationSettings(
    whichRoutine: whichRoutine ?? this.whichRoutine,
    morningRecovery: morningRecovery ?? this.morningRecovery,
    checkInReminder: checkInReminder ?? this.checkInReminder,
    checkInAt: checkInAt ?? this.checkInAt,
    garmin: garmin ?? this.garmin,
    quietHours: quietHours ?? this.quietHours,
    quietFrom: quietFrom ?? this.quietFrom,
    quietTo: quietTo ?? this.quietTo,
  );

  static String _time(TimeOfDay t) =>
      '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';

  static TimeOfDay _parse(Object? v, TimeOfDay fallback) {
    if (v is! String) return fallback;
    final parts = v.split(':');
    final h = parts.length == 2 ? int.tryParse(parts[0]) : null;
    final m = parts.length == 2 ? int.tryParse(parts[1]) : null;
    if (h == null || m == null || h < 0 || h > 23 || m < 0 || m > 59) {
      return fallback;
    }
    return TimeOfDay(hour: h, minute: m);
  }

  Map<String, Object?> toJson() => {
    'which_routine': whichRoutine,
    'morning_recovery': morningRecovery,
    'check_in_reminder': checkInReminder,
    'check_in_at': _time(checkInAt),
    'garmin': garmin,
    'quiet_hours': quietHours,
    'quiet_from': _time(quietFrom),
    'quiet_to': _time(quietTo),
  };

  /// As the API writes them (`NotificationSettings` in the contract).
  api.NotificationSettings toApi() => api.NotificationSettings(
    whichRoutine: whichRoutine,
    morningRecovery: morningRecovery,
    checkInReminder: checkInReminder,
    checkInTime: _time(checkInAt),
    garmin: garmin,
    quietHours: quietHours,
    quietFrom: _time(quietFrom),
    quietTo: _time(quietTo),
  );

  factory NotificationSettings.fromApi(api.NotificationSettings s) {
    const d = NotificationSettings();
    return NotificationSettings(
      whichRoutine: s.whichRoutine,
      morningRecovery: s.morningRecovery,
      checkInReminder: s.checkInReminder,
      checkInAt: _parse(s.checkInTime, d.checkInAt),
      garmin: s.garmin,
      quietHours: s.quietHours,
      quietFrom: _parse(s.quietFrom, d.quietFrom),
      quietTo: _parse(s.quietTo, d.quietTo),
    );
  }

  factory NotificationSettings.fromJson(Object? json) {
    const d = NotificationSettings();
    if (json is! Map) return d;
    bool flag(String k, bool fallback) =>
        json[k] is bool ? json[k] as bool : fallback;
    return NotificationSettings(
      whichRoutine: flag('which_routine', d.whichRoutine),
      morningRecovery: flag('morning_recovery', d.morningRecovery),
      checkInReminder: flag('check_in_reminder', d.checkInReminder),
      checkInAt: _parse(json['check_in_at'], d.checkInAt),
      garmin: flag('garmin', d.garmin),
      quietHours: flag('quiet_hours', d.quietHours),
      quietFrom: _parse(json['quiet_from'], d.quietFrom),
      quietTo: _parse(json['quiet_to'], d.quietTo),
    );
  }

  @override
  bool operator ==(Object other) =>
      other is NotificationSettings &&
      other.whichRoutine == whichRoutine &&
      other.morningRecovery == morningRecovery &&
      other.checkInReminder == checkInReminder &&
      other.checkInAt == checkInAt &&
      other.garmin == garmin &&
      other.quietHours == quietHours &&
      other.quietFrom == quietFrom &&
      other.quietTo == quietTo;

  @override
  int get hashCode => Object.hash(
    whichRoutine,
    morningRecovery,
    checkInReminder,
    checkInAt,
    garmin,
    quietHours,
    quietFrom,
    quietTo,
  );
}

/// The account's notification settings: the copy kept in the [JsonStore], refreshed from the server whenever it is
/// read, and each change sent to the server. A change made offline stays marked unsent and goes the next time.
final notificationSettingsProvider =
    AsyncNotifierProvider<NotificationSettingsController, NotificationSettings>(
      NotificationSettingsController.new,
    );

class NotificationSettingsController
    extends AsyncNotifier<NotificationSettings> {
  static const key = 'notifications';

  /// The copy's extra fields: whose settings they are, and whether a change hasn't reached the server.
  static const accountField = 'account';
  static const unsentField = 'unsent';

  @override
  Future<NotificationSettings> build() async {
    final stored = await ref.read(jsonStoreProvider).read(key);
    unawaited(Future.microtask(() => _sync(stored)));
    return NotificationSettings.fromJson(stored);
  }

  Future<void> set(NotificationSettings settings) async {
    state = AsyncData(settings);
    // Kept on the phone at once, under the account the copy was for; then sent for the account signed in.
    final stored = await ref.read(jsonStoreProvider).read(key);
    final previous = stored is Map ? stored[accountField] as String? : null;
    await _save(settings, previous, unsent: true);
    final account = await _account();
    if (account == null) return;
    if (account != previous) await _save(settings, account, unsent: true);
    await _send(settings, account);
  }

  /// Sends an unsent change of this account's, or else takes the server's settings.
  Future<void> _sync(Object? stored) async {
    final account = await _account();
    if (account == null) return;
    final unsent =
        stored is Map &&
        stored[unsentField] == true &&
        stored[accountField] == account;
    if (unsent) {
      await _send(NotificationSettings.fromJson(stored), account);
      return;
    }
    try {
      final server = NotificationSettings.fromApi(
        await ref.read(apiProvider).getNotificationSettings(),
      );
      if (!ref.mounted || await _account() != account) return;
      state = AsyncData(server);
      await _save(server, account, unsent: false);
    } on Object {
      // Offline or signed out: the copy stands.
    }
  }

  Future<void> _send(NotificationSettings settings, String account) async {
    try {
      await ref.read(apiProvider).putNotificationSettings(settings.toApi());
      if (!ref.mounted || state.value != settings) return;
      await _save(settings, account, unsent: false);
    } on Object {
      // Stays unsent, for the next time the settings are read.
    }
  }

  Future<void> _save(
    NotificationSettings settings,
    String? account, {
    required bool unsent,
  }) => ref.read(jsonStoreProvider).write(key, {
    ...settings.toJson(),
    accountField: ?account,
    unsentField: unsent,
  });

  Future<String?> _account() async {
    try {
      return (await ref.read(authProvider.notifier).current()).account?.id;
    } on Object {
      return null;
    }
  }
}
