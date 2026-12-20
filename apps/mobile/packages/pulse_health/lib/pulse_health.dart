/// Reads the phone's health store: Health Connect on Android, HealthKit on iOS.
///
/// The Dart side is shared; each platform implements the method channel `pulse/health` described here. Records come
/// back as maps in the shape of the API contract's `HealthSample` (`contracts/openapi.yaml`), so the app parses them
/// with the generated client and uploads them as they are. Each platform maps its own record types, units and
/// enums to the contract's; nothing else is platform-specific.
///
/// ## The channel
///
/// - `status()` → `"available"`, `"update_required"` (the store exists but needs an update, as Health Connect can)
///   or `"unavailable"`.
/// - `grantedTypes()` → the [HealthDataType.wireName]s the user allowed Pulse to read. HealthKit never says whether
///   reading was allowed, so on iOS these are the types the user has answered the permission sheet for; a type
///   they turned down reads as empty. iOS never lists `menstruation_period`, which HealthKit doesn't have.
/// - `requestPermissions({"types": [wireName…]})` → shows the platform's permission dialog for those types (and,
///   where the platform has one, the permission to read in the background), then returns `grantedTypes()`.
/// - `read({"type": wireName, "anchor": String?, "since_ms": int})` → one page of changes:
///   `{"samples": [HealthSample json…], "deleted_record_ids": [String…], "anchor": String, "has_more": bool}`.
///   With no anchor it reads the records that start from `since_ms` (milliseconds since the epoch, UTC); with one
///   it reads what was added, changed or deleted since the page that returned it. The anchor is opaque to Dart and
///   stays valid across launches. `has_more` means the next page is ready now.
/// - `anchorSaved({"anchor": String})` → null. The app saved this anchor, after uploading its page: the reads go on
///   after it, so what was read before it is never read again. iOS then prunes its food index of the nutrient
///   samples deleted up to that page. Android has nothing to do. Best effort: an anchor the platform doesn't know is
///   ignored.
///
/// Errors are `PlatformException`s with the codes in [HealthStoreException]: `anchor_expired` (the platform forgot
/// the anchor; read again without one), `permission_denied` and `unavailable`. They never carry health values.
///
/// The same plugin answers `pulse/time_zone`, the phone's IANA time zone ([PhoneTimeZone]).
library;

import 'package:flutter/services.dart';

export 'phone_time_zone.dart';

/// What Pulse reads, one per `HealthSampleKind` in the API contract.
enum HealthDataType {
  nutrition('nutrition'),
  weight('weight'),
  bodyFat('body_fat'),
  workout('workout'),
  menstruationPeriod('menstruation_period'),
  menstruationFlow('menstruation_flow'),
  steps('steps'),
  sleep('sleep');

  const HealthDataType(this.wireName);

  /// The name on the channel, which is also the contract's `HealthSampleKind`.
  final String wireName;

  static HealthDataType? fromWireName(String name) {
    for (final t in values) {
      if (t.wireName == name) return t;
    }
    return null;
  }
}

/// Whether the phone has a health store Pulse can read.
enum HealthStoreStatus {
  available,

  /// Health Connect is installed but needs an update first.
  updateRequired,

  /// No health store on this phone (or this platform has no implementation yet).
  unavailable,
}

/// One page of changes for one type.
class HealthPage {
  const HealthPage({
    required this.samples,
    required this.deletedRecordIds,
    required this.anchor,
    required this.hasMore,
  });

  factory HealthPage.fromChannel(Map<Object?, Object?> map) => HealthPage(
    samples: [
      for (final s in map['samples'] as List<Object?>? ?? const [])
        _jsonMap(s as Map<Object?, Object?>),
    ],
    deletedRecordIds: [
      for (final id in map['deleted_record_ids'] as List<Object?>? ?? const [])
        id as String,
    ],
    anchor: map['anchor'] as String,
    hasMore: map['has_more'] as bool? ?? false,
  );

  /// New and changed records, as the contract's `HealthSample` JSON.
  final List<Map<String, dynamic>> samples;

  /// The platform ids of records deleted since the anchor read from.
  final List<String> deletedRecordIds;

  /// Where the next read continues from. Saved once this page is uploaded.
  final String anchor;

  /// Whether another page is ready now.
  final bool hasMore;
}

/// A failure of the health store. [code] is one of the constants; the message never carries health values.
class HealthStoreException implements Exception {
  const HealthStoreException(this.code);

  /// The platform no longer knows the anchor (Health Connect forgets them after 30 days). Read again without one.
  static const anchorExpired = 'anchor_expired';

  /// The user hasn't allowed (or no longer allows) reading this type, at least not now: Health Connect needs a
  /// separate permission to read while the app is in the background.
  static const permissionDenied = 'permission_denied';

  /// The health store isn't there, or can't be used now.
  static const unavailable = 'unavailable';

  /// Anything else.
  static const failed = 'failed';

  final String code;

  @override
  String toString() => 'HealthStoreException($code)';
}

/// The phone's health store, through the `pulse/health` channel.
class PulseHealth {
  const PulseHealth({this._channel = const MethodChannel('pulse/health')});

  final MethodChannel _channel;

  Future<HealthStoreStatus> status() async {
    try {
      return switch (await _channel.invokeMethod<String>('status')) {
        'available' => HealthStoreStatus.available,
        'update_required' => HealthStoreStatus.updateRequired,
        _ => HealthStoreStatus.unavailable,
      };
    } on MissingPluginException {
      return HealthStoreStatus.unavailable;
    }
  }

  /// The types the user allowed Pulse to read.
  Future<Set<HealthDataType>> grantedTypes() =>
      _call(() => _channel.invokeListMethod<String>('grantedTypes'))
          .then(_types);

  /// Asks for permission to read [types] (only the ones a feature needs; the user may grant any subset), and
  /// returns what is granted afterwards.
  Future<Set<HealthDataType>> requestPermissions(Set<HealthDataType> types) =>
      _call(
        () => _channel.invokeListMethod<String>('requestPermissions', {
          'types': [for (final t in types) t.wireName],
        }),
      ).then(_types);

  /// Reads one page of [type]: from [anchor], or, with none, the records starting from [since].
  Future<HealthPage> read(
    HealthDataType type, {
    String? anchor,
    required DateTime since,
  }) async {
    final map = await _call(
      () => _channel.invokeMapMethod<Object?, Object?>('read', {
        'type': type.wireName,
        'anchor': anchor,
        'since_ms': since.toUtc().millisecondsSinceEpoch,
      }),
    );
    if (map == null) {
      throw const HealthStoreException(HealthStoreException.failed);
    }
    return HealthPage.fromChannel(map);
  }

  /// Tells the platform the app saved [anchor] (see `anchorSaved` above). Never fails: the reads don't depend on it.
  Future<void> anchorSaved(String anchor) async {
    try {
      await _channel.invokeMethod<void>('anchorSaved', {'anchor': anchor});
    } on MissingPluginException {
      // A platform with nothing to prune.
    } on PlatformException {
      // Pruning is housekeeping; the next saved anchor tries again.
    }
  }

  Future<T> _call<T>(Future<T> Function() call) async {
    try {
      return await call();
    } on MissingPluginException {
      throw const HealthStoreException(HealthStoreException.unavailable);
    } on PlatformException catch (e) {
      throw HealthStoreException(switch (e.code) {
        HealthStoreException.anchorExpired ||
        HealthStoreException.permissionDenied ||
        HealthStoreException.unavailable => e.code,
        _ => HealthStoreException.failed,
      });
    }
  }

  static Set<HealthDataType> _types(List<String>? names) => {
    for (final n in names ?? const <String>[]) ?HealthDataType.fromWireName(n),
  };
}

Map<String, dynamic> _jsonMap(Map<Object?, Object?> map) => {
  for (final MapEntry(:key, :value) in map.entries) key as String: _json(value),
};

Object? _json(Object? value) => switch (value) {
  final Map<Object?, Object?> m => _jsonMap(m),
  final List<Object?> l => [for (final v in l) _json(v)],
  _ => value,
};
