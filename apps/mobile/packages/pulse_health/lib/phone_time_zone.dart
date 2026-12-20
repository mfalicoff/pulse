/// The phone's IANA time zone (`Europe/Paris`), which Dart doesn't expose.
///
/// ## The channel
///
/// `pulse/time_zone`, answered by the same plugin as `pulse/health` on both platforms:
///
/// - `current()` → the phone's time zone id now: `TimeZone.getDefault().id` on Android, `TimeZone.current` on iOS
///   (reset first, so a zone changed since the app started is read).
library;

import 'package:flutter/services.dart';

/// The phone's time zone, read from the platform on every call so a change (travel, a setting) is seen at once.
class PhoneTimeZone {
  const PhoneTimeZone({this._channel = const MethodChannel('pulse/time_zone')});

  final MethodChannel _channel;

  /// The phone's IANA zone, or null when the platform has none to give (no implementation, or an id that isn't an
  /// IANA name, such as Android's custom `GMT+05:30`).
  Future<String?> current() async {
    try {
      final name = await _channel.invokeMethod<String>('current');
      return name != null && isIanaName(name) ? name : null;
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }

  /// Whether [name] has the shape of an IANA zone name: `UTC`, `Europe/Paris`, `America/Argentina/Buenos_Aires`,
  /// `Etc/GMT+5`. Offsets written with a colon (`GMT+05:30`) aren't.
  static bool isIanaName(String name) => _iana.hasMatch(name);

  static final _iana = RegExp(
    r'^[A-Za-z][A-Za-z0-9_+\-]*(/[A-Za-z0-9_+\-]+)*$',
  );
}
