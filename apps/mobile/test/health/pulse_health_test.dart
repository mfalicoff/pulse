import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse_health/pulse_health.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('pulse/health');
  const health = PulseHealth();
  late List<MethodCall> calls;

  void answer(Object? Function(MethodCall call) handler) {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call);
          return handler(call);
        });
  }

  setUp(() => calls = []);
  tearDown(
    () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null),
  );

  test('the wire names are the contract\'s HealthSampleKind', () {
    expect(HealthDataType.values.map((t) => t.wireName), [
      'nutrition',
      'weight',
      'body_fat',
      'workout',
      'menstruation_period',
      'menstruation_flow',
      'steps',
      'sleep',
    ]);
  });

  test('status', () async {
    answer((_) => 'available');
    expect(await health.status(), HealthStoreStatus.available);
    answer((_) => 'update_required');
    expect(await health.status(), HealthStoreStatus.updateRequired);
    answer((_) => 'unavailable');
    expect(await health.status(), HealthStoreStatus.unavailable);
  });

  test('a platform without an implementation has no health store', () async {
    expect(await health.status(), HealthStoreStatus.unavailable);
    await expectLater(
      health.grantedTypes(),
      throwsA(
        isA<HealthStoreException>().having(
          (e) => e.code,
          'code',
          HealthStoreException.unavailable,
        ),
      ),
    );
  });

  test('granted types ignore names this version does not know', () async {
    answer((_) => ['weight', 'sleep', 'blood_glucose']);
    expect(await health.grantedTypes(), {
      HealthDataType.weight,
      HealthDataType.sleep,
    });
  });

  test('asks for the types given', () async {
    answer((_) => ['body_fat']);
    expect(
      await health.requestPermissions({
        HealthDataType.bodyFat,
        HealthDataType.menstruationFlow,
      }),
      {HealthDataType.bodyFat},
    );
    expect(calls.single.method, 'requestPermissions');
    expect(calls.single.arguments, {
      'types': ['body_fat', 'menstruation_flow'],
    });
  });

  test('reads a page', () async {
    answer(
      (_) => {
        'samples': [
          {
            'record_id': 'r-1',
            'kind': 'sleep',
            'start': '2026-03-01T22:00:00Z',
            'end': '2026-03-02T06:00:00Z',
            'utc_offset_min': -300,
            'sleep': {
              'stages': [
                {
                  'stage': 'deep',
                  'start': '2026-03-01T23:00:00Z',
                  'end': '2026-03-01T23:30:00Z',
                },
              ],
            },
          },
        ],
        'deleted_record_ids': ['r-0'],
        'anchor': '{"token":"t"}',
        'has_more': true,
      },
    );

    final page = await health.read(
      HealthDataType.sleep,
      anchor: 'a',
      since: DateTime.utc(2026, 2, 1),
    );

    expect(calls.single.arguments, {
      'type': 'sleep',
      'anchor': 'a',
      'since_ms': DateTime.utc(2026, 2, 1).millisecondsSinceEpoch,
    });
    expect(page.samples.single['record_id'], 'r-1');
    expect(
      (page.samples.single['sleep'] as Map<String, dynamic>)['stages'],
      isA<List<dynamic>>(),
    );
    expect(page.deletedRecordIds, ['r-0']);
    expect(page.anchor, '{"token":"t"}');
    expect(page.hasMore, isTrue);
  });

  test('platform errors become HealthStoreException codes', () async {
    for (final (code, expected) in [
      ('anchor_expired', HealthStoreException.anchorExpired),
      ('permission_denied', HealthStoreException.permissionDenied),
      ('unavailable', HealthStoreException.unavailable),
      ('something_else', HealthStoreException.failed),
    ]) {
      answer((_) => throw PlatformException(code: code));
      await expectLater(
        health.read(HealthDataType.weight, since: DateTime.utc(2026)),
        throwsA(
          isA<HealthStoreException>().having((e) => e.code, 'code', expected),
        ),
      );
    }
  });

  test('anchorSaved tells the platform, and never fails', () async {
    answer((_) => null);
    await health.anchorSaved('{"token":"t"}');
    expect(calls.single.method, 'anchorSaved');
    expect(calls.single.arguments, {'anchor': '{"token":"t"}'});

    answer((_) => throw PlatformException(code: 'failed'));
    await health.anchorSaved('a');

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
    await health.anchorSaved('a');
  });
}
