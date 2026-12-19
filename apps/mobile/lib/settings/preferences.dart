/// The settings the phone keeps itself: units, and which notifications it raises and when. Notifications are raised
/// on the phone ([notifications.md](../../../../docs/pulse/notifications.md)), so their settings live here; units
/// only change how values are shown.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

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

/// The phone's notification settings, kept in the [JsonStore].
final notificationSettingsProvider =
    AsyncNotifierProvider<NotificationSettingsController, NotificationSettings>(
      NotificationSettingsController.new,
    );

class NotificationSettingsController
    extends AsyncNotifier<NotificationSettings> {
  static const key = 'notifications';

  @override
  Future<NotificationSettings> build() async => NotificationSettings.fromJson(
    await ref.read(jsonStoreProvider).read(key),
  );

  Future<void> set(NotificationSettings settings) async {
    state = AsyncData(settings);
    await ref.read(jsonStoreProvider).write(key, settings.toJson());
  }
}
