/// What the Connect screen shows: the account's sources as the server and the phone's health store report them.
library;

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse_health/pulse_health.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../health/health_sync.dart';
import '../settings/preferences.dart';

/// The phone's health permissions as the Connect screen lists them: one row per kind of data, each asking for the
/// [HealthDataType]s it reads, with what Pulse uses it for ([why]).
enum HealthPermission {
  steps('Steps', {
    HealthDataType.steps,
  }, 'Adds your steps to strain when there is no Garmin.'),
  sleep('Sleep', {
    HealthDataType.sleep,
  }, 'Scores your sleep when there is no Garmin.'),
  workouts(
    'Exercise sessions',
    {HealthDataType.workout},
    'Finds your MacroFactor Workouts sessions, and workouts your watch didn\'t record.',
  ),
  nutrition('Nutrition', {
    HealthDataType.nutrition,
  }, 'Your fuel score, energy balance and meal timing.'),
  weight('Weight and body fat', {
    HealthDataType.weight,
    HealthDataType.bodyFat,
  }, 'Your weight trend, power to weight and protein targets.'),
  cycle(
    'Menstrual cycle',
    {HealthDataType.menstruationPeriod, HealthDataType.menstruationFlow},
    'Lets recovery and training follow your cycle, when cycle tracking is on.',
  );

  const HealthPermission(this.label, this.types, this.why);

  final String label;
  final Set<HealthDataType> types;

  /// What Pulse uses it for, one sentence.
  final String why;

  /// What the Health Connect (or Apple Health) row asks for: everything but the cycle, which is asked for on its
  /// own row, only by someone who tracks it.
  static Set<HealthDataType> get everyday => {
    for (final p in values)
      if (p != cycle) ...p.types,
  };

  /// What the MacroFactor row asks for: its food and weight, written to the health store.
  static Set<HealthDataType> get macroFactor => {
    ...nutrition.types,
    ...weight.types,
  };
}

/// Whether a health permission is allowed.
enum PermissionState {
  allowed('Allowed'),

  /// Some of its types are allowed, not all (weight without body fat).
  partly('Partly allowed'),
  notAsked('Not asked'),
  notAllowed('Not allowed');

  const PermissionState(this.label);

  final String label;
}

/// The phone's health store: whether it is there, what Pulse may read and what it has asked for.
@immutable
class HealthAccess {
  const HealthAccess({
    required this.status,
    this.granted = const {},
    this.asked = const {},
  });

  final HealthStoreStatus status;
  final Set<HealthDataType> granted;

  /// The types Pulse has asked for on this phone, granted or not.
  final Set<HealthDataType> asked;

  bool get available => status == HealthStoreStatus.available;

  bool get connected => available && granted.isNotEmpty;

  PermissionState stateOf(HealthPermission p) {
    final allowed = p.types.where(granted.contains).length;
    if (allowed == p.types.length) return PermissionState.allowed;
    if (allowed > 0) return PermissionState.partly;
    return p.types.any(asked.contains)
        ? PermissionState.notAllowed
        : PermissionState.notAsked;
  }

  HealthAccess copyWith({
    Set<HealthDataType>? granted,
    Set<HealthDataType>? asked,
  }) => HealthAccess(
    status: status,
    granted: granted ?? this.granted,
    asked: asked ?? this.asked,
  );
}

/// Everything the Connect screen shows. A source the server couldn't be asked about is null.
@immutable
class ConnectState {
  const ConnectState({
    this.garmin,
    required this.health,
    this.lastImport,
    this.routines,
    this.maxHr,
    this.bodyWeightKg,
    this.bodyWeightSource,
    this.sleepGoal,
    this.pounds = false,
  });

  final GarminStatus? garmin;
  final HealthAccess health;

  /// The last MacroFactor import, when there was one.
  final MacroFactorImport? lastImport;

  /// How many routines the account has.
  final int? routines;

  /// The max heart rate set in the running heart-rate zones, in beats per minute.
  final int? maxHr;

  /// The latest body weight and where it came from, such as "Garmin Index scale". The API doesn't serve it yet,
  /// so it is null until it does; the screen draws it when given.
  final double? bodyWeightKg;
  final String? bodyWeightSource;

  /// The base sleep goal Pulse adjusts each night. Not served by the API yet, like [bodyWeightKg].
  final Duration? sleepGoal;

  /// Whether weights show in pounds (the unit settings).
  final bool pounds;

  bool get garminConnected => garmin?.connected ?? false;

  /// MacroFactor reaches Pulse through the health store (its food) or an import of its export.
  bool get macroFactorConnected =>
      lastImport != null ||
      (health.available && health.granted.contains(HealthDataType.nutrition));

  /// How many of Garmin, the health store and MacroFactor are connected, as Settings counts them.
  int get connectedCount => [
    garminConnected,
    health.connected,
    macroFactorConnected,
  ].where((on) => on).length;

  ConnectState copyWith({GarminStatus? garmin, HealthAccess? health}) =>
      ConnectState(
        garmin: garmin ?? this.garmin,
        health: health ?? this.health,
        lastImport: lastImport,
        routines: routines,
        maxHr: maxHr,
        bodyWeightKg: bodyWeightKg,
        bodyWeightSource: bodyWeightSource,
        sleepGoal: sleepGoal,
        pounds: pounds,
      );
}

/// The account's sources, loaded from the server and the phone.
final connectProvider =
    AsyncNotifierProvider.autoDispose<ConnectController, ConnectState>(
      ConnectController.new,
    );

class ConnectController extends AsyncNotifier<ConnectState> {
  /// Where the phone keeps the health types it has asked for (never health values).
  static const askedKey = 'health_permissions_asked';

  @override
  Future<ConnectState> build() async {
    final api = ref.read(apiProvider);
    Future<T?> maybe<T>(Future<T> Function() read) async {
      try {
        return await read();
      } on Exception {
        return null;
      }
    }

    final garmin = maybe(api.getGarmin);
    final lastImport = maybe(api.getMacroFactorImport);
    final routines = maybe(api.listRoutines);
    final zones = maybe(() => api.getZones());
    final health = _health();
    final running = (await zones)?.kinds
        .where((k) => k.kind == ZoneKind.heartRateRunning)
        .firstOrNull;
    return ConnectState(
      garmin: await garmin,
      health: await health,
      lastImport: (await lastImport)?.lastImport,
      routines: (await routines)?.routines.length,
      maxHr: running?.thresholds.maxHrBpm?.value,
      pounds:
          (await maybe(() => ref.read(unitSettingsProvider.future)))?.weight ==
          UnitPair.imperial,
    );
  }

  Future<HealthAccess> _health() async {
    final store = ref.read(healthStoreProvider);
    final asked = await _asked();
    try {
      final status = await store.status();
      if (status != HealthStoreStatus.available) {
        return HealthAccess(status: status, asked: asked);
      }
      return HealthAccess(
        status: status,
        granted: await store.grantedTypes(),
        asked: asked,
      );
    } on HealthStoreException {
      return HealthAccess(status: HealthStoreStatus.unavailable, asked: asked);
    }
  }

  Future<Set<HealthDataType>> _asked() async {
    final stored = await ref.read(jsonStoreProvider).read(askedKey);
    return {
      if (stored is List)
        for (final name in stored.whereType<String>())
          ?HealthDataType.fromWireName(name),
    };
  }

  /// Checks [key] with Garmin and saves it. Throws the server's [ApiException] (or a [NetworkException]) when it
  /// isn't saved.
  Future<GarminStatus> saveGarminKey(String key) async {
    final status = await ref
        .read(apiProvider)
        .putGarminKey(GarminKeyRequest(key: key.trim()));
    _update((s) => s.copyWith(garmin: status));
    return status;
  }

  /// Deletes the Garmin key. What was synced stays.
  Future<void> disconnectGarmin() async {
    try {
      await ref.read(apiProvider).deleteGarminKey();
    } on ApiException catch (e) {
      // Already gone: the screen catches up.
      if (e.statusCode != 404) rethrow;
    }
    _update((s) => s.copyWith(garmin: const GarminStatus(connected: false)));
  }

  /// Asks the phone for [types], remembers that they were asked for, and uploads what is newly allowed.
  Future<void> requestHealth(Set<HealthDataType> types) async {
    final current = state.value?.health;
    if (current == null || !current.available) return;
    final asked = {...current.asked, ...types};
    await ref.read(jsonStoreProvider).write(askedKey, [
      for (final t in asked) t.wireName,
    ]);
    Set<HealthDataType> granted;
    try {
      granted = await ref.read(healthStoreProvider).requestPermissions(types);
    } on HealthStoreException {
      granted = current.granted;
    }
    _update(
      (s) => s.copyWith(
        health: s.health.copyWith(granted: granted, asked: asked),
      ),
    );
    if (granted.difference(current.granted).isNotEmpty) {
      unawaited(ref.read(healthSyncProvider).run());
    }
  }

  void _update(ConnectState Function(ConnectState) change) {
    final current = state.value;
    if (current != null) state = AsyncData(change(current));
  }
}
