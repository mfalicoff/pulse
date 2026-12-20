import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/time_zone.dart';
import 'package:pulse_health/pulse_health.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('pulse/time_zone');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

  void answer(Object? Function(MethodCall call) handler) => messenger
      .setMockMethodCallHandler(channel, (call) async => handler(call));

  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  group('the phone time zone', () {
    test('is the platform\'s IANA name, read on every call', () async {
      var zone = 'Europe/Paris';
      final calls = <String>[];
      answer((call) {
        calls.add(call.method);
        return zone;
      });
      const phone = PhoneTimeZone();
      expect(await phone.current(), 'Europe/Paris');
      zone = 'America/Argentina/Buenos_Aires';
      expect(await phone.current(), 'America/Argentina/Buenos_Aires');
      expect(calls, ['current', 'current']);
    });

    test('is null for an id that isn\'t an IANA name, or no answer', () async {
      answer((_) => 'GMT+05:30');
      expect(await const PhoneTimeZone().current(), isNull);
      answer((_) => throw PlatformException(code: 'failed'));
      expect(await const PhoneTimeZone().current(), isNull);
      messenger.setMockMethodCallHandler(channel, null);
      expect(await const PhoneTimeZone().current(), isNull);
    });

    test('names have the IANA shape', () {
      for (final name in [
        'UTC',
        'Etc/UTC',
        'Etc/GMT+5',
        'Europe/Paris',
        'Asia/Kolkata',
        'America/St_Johns',
        'America/Argentina/Buenos_Aires',
      ]) {
        expect(PhoneTimeZone.isIanaName(name), isTrue, reason: name);
      }
      for (final name in [
        '',
        'GMT+05:30',
        '/Paris',
        'Europe/',
        'Europe Paris',
      ]) {
        expect(PhoneTimeZone.isIanaName(name), isFalse, reason: name);
      }
    });
  });

  group('the zone the app sends', () {
    test(
      'is the phone\'s, even at an offset that isn\'t whole hours',
      () async {
        answer((_) => 'Asia/Kolkata');
        expect(
          await const AppTimeZone().at(DateTime.utc(2026)),
          'Asia/Kolkata',
        );
      },
    );

    test('falls back to the fixed-offset zone without one', () async {
      expect(await const AppTimeZone().at(DateTime.utc(2026)), 'Etc/UTC');
      answer((_) => 'GMT+05:30');
      expect(await const AppTimeZone().at(DateTime.utc(2026)), 'Etc/UTC');
    });

    test('the fallback is the offset as an Etc zone', () {
      expect(fixedOffsetZone(DateTime.utc(2026)), 'Etc/UTC');
    });
  });
}
