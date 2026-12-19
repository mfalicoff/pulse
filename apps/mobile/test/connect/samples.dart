// The connect cards' invented data: a made-up account, never real health data.
import 'package:pulse/api/api.g.dart';
import 'package:pulse/connect/connect_data.dart';
import 'package:pulse_health/pulse_health.dart';

/// Day 9 of the calibration that started on 9 December.
final sampleNow = DateTime(2026, 12, 17, 9, 30);

/// An invented key, as the card shows it.
const sampleKey = 'gpk_live_4fN2xR8vLq0TzW1mB6yH9cKd7Q2X';

GarminStatus sampleGarmin({
  GarminKeyExpiry expiry = GarminKeyExpiry.ok,
  String historyFrom = '2026-12-09',
}) => GarminStatus(
  connected: true,
  key: GarminKey(
    last4: '7Q2X',
    savedAt: DateTime.utc(2026, 10, 23, 8),
    expiresAt: expiry == GarminKeyExpiry.expiring
        ? DateTime(2026, 12, 30, 12)
        : DateTime(2027, 6, 14, 12),
    daysLeft: expiry == GarminKeyExpiry.expiring ? 12 : 179,
    expiry: expiry,
  ),
  lastSyncedAt: sampleNow.subtract(const Duration(minutes: 6)),
  historyFrom: historyFrom,
  syncedThrough: '2026-12-17',
);

/// Every source connected; everything but the cycle allowed.
final sampleConnect = ConnectState(
  garmin: sampleGarmin(),
  health: HealthAccess(
    status: HealthStoreStatus.available,
    granted: HealthPermission.everyday,
    asked: HealthPermission.everyday,
  ),
  routines: 4,
  maxHr: 191,
  bodyWeightKg: 78.4,
  bodyWeightSource: 'Garmin Index scale',
  sleepGoal: Duration(hours: 8),
);
