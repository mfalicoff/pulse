/// The time zone the app sends with its requests: the server places a recording without its own UTC offset on a
/// local date, and tells whether a day is over, in it.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:pulse_health/pulse_health.dart';

/// The zone to send. Every request that names a zone gets it from here.
final timeZoneProvider = Provider<AppTimeZone>((ref) => const AppTimeZone());

class AppTimeZone {
  const AppTimeZone([this._phone = const PhoneTimeZone()]);

  final PhoneTimeZone _phone;

  /// The phone's IANA zone (`Europe/Paris`), read on every call so travel is seen at once. When the platform has
  /// none to give, the fixed-offset zone of [now]'s offset ([fixedOffsetZone]).
  Future<String?> at(DateTime now) async =>
      await _phone.current() ?? fixedOffsetZone(now);
}

/// The fixed-offset zone of [now]'s offset (`Etc/GMT+5` is UTC−5), or null (UTC) for an offset that isn't whole
/// hours: only the fallback when the phone's IANA zone can't be read, since it misses daylight-saving changes.
String? fixedOffsetZone(DateTime now) {
  final offset = now.timeZoneOffset;
  if (offset.inMinutes % 60 != 0) return null;
  final hours = offset.inHours;
  if (hours == 0) return 'Etc/UTC';
  // The Etc zones' signs are inverted: Etc/GMT+5 is five hours behind UTC.
  return hours > 0 ? 'Etc/GMT-$hours' : 'Etc/GMT+${-hours}';
}
