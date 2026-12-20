/// The account's settings: units, which change how values are shown (on every phone, and in what the server writes,
/// such as a workout's splits), and which notifications Pulse raises and when. Notifications are raised on the phone
/// ([notifications.md](../../../../docs/pulse/notifications.md)), but the server holds their settings (it raises no
/// notification of a type turned off, and holds them back during the quiet hours). The server holds both; the phone
/// keeps a copy of each ([ServerCopyController]) and sends each change. The sex for calculations, which weights the
/// workout detail's TRIMP, is held the same way.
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

  /// As the API writes them (`UnitSettings` in the contract).
  api.UnitSettings toApi() => api.UnitSettings(
    distance: distance == UnitPair.imperial
        ? api.DistanceUnit.mi
        : api.DistanceUnit.km,
    weight: weight == UnitPair.imperial ? api.WeightUnit.lb : api.WeightUnit.kg,
    temperature: temperature == UnitPair.imperial
        ? api.TemperatureUnit.f
        : api.TemperatureUnit.c,
    pool: pool == UnitPair.imperial ? api.PoolUnit.yd : api.PoolUnit.m,
    weekStart: weekStartsSunday ? api.WeekStart.sunday : api.WeekStart.monday,
    clock: clock12h ? api.ClockFormat.v12h : api.ClockFormat.v24h,
  );

  factory UnitSettings.fromApi(api.UnitSettings u) => UnitSettings(
    distance: u.distance == api.DistanceUnit.mi
        ? UnitPair.imperial
        : UnitPair.metric,
    weight: u.weight == api.WeightUnit.lb ? UnitPair.imperial : UnitPair.metric,
    temperature: u.temperature == api.TemperatureUnit.f
        ? UnitPair.imperial
        : UnitPair.metric,
    pool: u.pool == api.PoolUnit.yd ? UnitPair.imperial : UnitPair.metric,
    weekStartsSunday: u.weekStart == api.WeekStart.sunday,
    clock12h: u.clock == api.ClockFormat.v12h,
  );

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

/// The account's units: the copy kept in the [JsonStore], refreshed from the server whenever they are read, and each
/// change sent to the server ([ServerCopyController]).
final unitSettingsProvider =
    AsyncNotifierProvider<UnitSettingsController, UnitSettings>(
      UnitSettingsController.new,
    );

class UnitSettingsController extends ServerCopyController<UnitSettings> {
  static const key = 'units';

  @override
  String get storeKey => key;

  @override
  UnitSettings fromJson(Object? json) => UnitSettings.fromJson(json);

  @override
  Map<String, Object?> toJson(UnitSettings value) => value.toJson();

  @override
  Future<UnitSettings> fetch(api.PulseApi api) async =>
      UnitSettings.fromApi((await api.getSettings()).units);

  @override
  Future<void> send(api.PulseApi api, UnitSettings value) =>
      api.putUnitSettings(value.toApi());

  /// Units were the phone's alone before the server held them: a copy from then is the user's choice, sent once.
  @override
  bool get legacyCopyIsUnsent => true;
}

/// The sex the score calculations use (the workout detail's TRIMP), as the settings index words it.
extension SexForCalculationsLabel on api.SexForCalculations {
  String get label => switch (this) {
    api.SexForCalculations.male => 'Male',
    api.SexForCalculations.female => 'Female',
    api.SexForCalculations.notSet => 'Not set',
  };
}

/// The account's sex for calculations: the copy kept in the [JsonStore], refreshed from the server whenever it is
/// read, and each change sent to the server ([ServerCopyController]). Not set until the user picks one, and from a
/// server too old to hold it. Health-adjacent: never logged.
final sexForCalculationsProvider =
    AsyncNotifierProvider<SexForCalculationsController, api.SexForCalculations>(
      SexForCalculationsController.new,
    );

class SexForCalculationsController
    extends ServerCopyController<api.SexForCalculations> {
  static const key = 'calculations';

  @override
  String get storeKey => key;

  @override
  api.SexForCalculations fromJson(Object? json) {
    final sex = json is Map ? json['sex'] : null;
    return api.SexForCalculations.values.firstWhere(
      (v) => v.value == sex,
      orElse: () => api.SexForCalculations.notSet,
    );
  }

  @override
  Map<String, Object?> toJson(api.SexForCalculations value) => {
    'sex': value.value,
  };

  @override
  Future<api.SexForCalculations> fetch(api.PulseApi client) async =>
      (await client.getSettings()).calculations?.sex ??
      api.SexForCalculations.notSet;

  @override
  Future<void> send(api.PulseApi client, api.SexForCalculations value) =>
      client.putCalculationSettings(api.CalculationSettings(sex: value));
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

/// The account's notification settings: the copy kept in the [JsonStore], refreshed from the server whenever they
/// are read, and each change sent to the server ([ServerCopyController]).
final notificationSettingsProvider =
    AsyncNotifierProvider<NotificationSettingsController, NotificationSettings>(
      NotificationSettingsController.new,
    );

class NotificationSettingsController
    extends ServerCopyController<NotificationSettings> {
  static const key = 'notifications';

  @override
  String get storeKey => key;

  @override
  NotificationSettings fromJson(Object? json) =>
      NotificationSettings.fromJson(json);

  @override
  Map<String, Object?> toJson(NotificationSettings value) => value.toJson();

  @override
  Future<NotificationSettings> fetch(api.PulseApi api) async =>
      NotificationSettings.fromApi(await api.getNotificationSettings());

  @override
  Future<void> send(api.PulseApi api, NotificationSettings value) =>
      api.putNotificationSettings(value.toApi());
}

/// Settings the server holds and the phone keeps a copy of, in the [JsonStore] under [storeKey]: the copy is shown at
/// once, then refreshed from the server whenever the settings are read, and each change is sent to the server. A
/// change made offline stays marked unsent and goes the next time they are read. The copy names the account it is
/// for, so another account's unsent change is never sent.
abstract class ServerCopyController<T> extends AsyncNotifier<T> {
  /// The copy's extra fields: whose settings they are, and whether a change hasn't reached the server.
  static const accountField = 'account';
  static const unsentField = 'unsent';

  String get storeKey;
  T fromJson(Object? json);
  Map<String, Object?> toJson(T value);

  /// The server's settings.
  Future<T> fetch(api.PulseApi api);

  /// Saves [value] on the server.
  Future<void> send(api.PulseApi api, T value);

  /// Whether a copy saved before the server held these settings (with neither [accountField] nor [unsentField]) is a
  /// change the server hasn't heard of, sent for the account signed in.
  bool get legacyCopyIsUnsent => false;

  @override
  Future<T> build() async {
    final stored = await ref.read(jsonStoreProvider).read(storeKey);
    unawaited(Future.microtask(() => _sync(stored)));
    return fromJson(stored);
  }

  Future<void> set(T settings) async {
    state = AsyncData(settings);
    // Kept on the phone at once, under the account the copy was for; then sent for the account signed in.
    final stored = await ref.read(jsonStoreProvider).read(storeKey);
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
    final legacy =
        legacyCopyIsUnsent &&
        stored is Map &&
        !stored.containsKey(unsentField) &&
        !stored.containsKey(accountField);
    final unsent =
        legacy ||
        stored is Map &&
            stored[unsentField] == true &&
            stored[accountField] == account;
    if (unsent) {
      await _send(fromJson(stored), account);
      return;
    }
    try {
      final server = await fetch(ref.read(apiProvider));
      if (!ref.mounted || await _account() != account) return;
      state = AsyncData(server);
      await _save(server, account, unsent: false);
    } on Object {
      // Offline or signed out: the copy stands.
    }
  }

  Future<void> _send(T settings, String account) async {
    try {
      await send(ref.read(apiProvider), settings);
      if (!ref.mounted || state.value != settings) return;
      await _save(settings, account, unsent: false);
    } on Object {
      // Stays unsent, for the next time the settings are read.
    }
  }

  Future<void> _save(T settings, String? account, {required bool unsent}) =>
      ref.read(jsonStoreProvider).write(storeKey, {
        ...toJson(settings),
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
