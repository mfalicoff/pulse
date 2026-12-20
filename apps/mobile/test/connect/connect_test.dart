// Connect data and the Garmin key sheet: what they show and what they send, against an invented server and an
// invented health store.
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/connect/connect_data.dart';
import 'package:pulse/connect/connect_screen.dart';
import 'package:pulse/connect/garmin_key_sheet.dart';
import 'package:pulse/health/health_sync.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse_health/pulse_health.dart';

import '../support/fake_server.dart';
import 'samples.dart';

/// A health store that grants what it is asked for, unless [deny] has it, and has nothing to read.
class _FakeHealth implements PulseHealth {
  HealthStoreStatus storeStatus = HealthStoreStatus.available;
  Set<HealthDataType> granted = {};
  Set<HealthDataType> deny = {};
  final requested = <Set<HealthDataType>>[];

  @override
  Future<HealthStoreStatus> status() async => storeStatus;

  @override
  Future<Set<HealthDataType>> grantedTypes() async => granted;

  @override
  Future<Set<HealthDataType>> requestPermissions(
    Set<HealthDataType> types,
  ) async {
    requested.add(types);
    granted = {...granted, ...types.difference(deny)};
    return granted;
  }

  @override
  Future<HealthPage> read(
    HealthDataType type, {
    String? anchor,
    required DateTime since,
  }) async => const HealthPage(
    samples: [],
    deletedRecordIds: [],
    anchor: 'a',
    hasMore: false,
  );

  @override
  Future<void> anchorSaved(String anchor) async {}
}

/// A phone tall enough for the whole screen, so every row can be tapped.
void _tall(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(390, 2400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

Widget _app(Widget child) =>
    MaterialApp(theme: pulseTheme(Brightness.dark), home: child);

ApiException _refused(String code, [int status = 422]) => ApiException(
  status,
  ApiError(code: code, message: 'refused', requestId: 'req-1'),
);

void main() {
  group('calibration', () {
    test('counts the days of Garmin history, the first one as day 1', () {
      expect(calibration('2026-12-09', sampleNow), (
        day: 9,
        ready: DateTime(2026, 12, 23),
      ));
      expect(calibration('2026-12-17', sampleNow)?.day, 1);
    });

    test('is over after 14 days, and unknown without history', () {
      expect(calibration('2026-12-04', sampleNow), isNull);
      expect(calibration('2026-10-23', sampleNow), isNull);
      expect(calibration(null, sampleNow), isNull);
      expect(calibration('not a date', sampleNow), isNull);
    });
  });

  test('the last sync is told relative to now', () {
    String ago(Duration d) => agoLabel(sampleNow.subtract(d), sampleNow);
    expect(ago(const Duration(seconds: 20)), 'just now');
    expect(ago(const Duration(minutes: 6)), '6 min ago');
    expect(ago(const Duration(hours: 1)), '1 hour ago');
    expect(ago(const Duration(hours: 5)), '5 hours ago');
    expect(ago(const Duration(days: 2)), '2 days ago');
  });

  test('a permission is allowed, partly allowed, not allowed or not asked', () {
    const access = HealthAccess(
      status: HealthStoreStatus.available,
      granted: {HealthDataType.weight, HealthDataType.steps},
      asked: {
        HealthDataType.weight,
        HealthDataType.bodyFat,
        HealthDataType.steps,
        HealthDataType.sleep,
      },
    );
    expect(access.stateOf(HealthPermission.steps), PermissionState.allowed);
    expect(access.stateOf(HealthPermission.weight), PermissionState.partly);
    expect(access.stateOf(HealthPermission.sleep), PermissionState.notAllowed);
    expect(access.stateOf(HealthPermission.cycle), PermissionState.notAsked);
  });

  test('a refused key is explained without the server\'s words', () {
    expect(
      garminKeyError(_refused('garmin_key_rejected')),
      contains("Garmin didn't accept this key"),
    );
    expect(garminKeyError(_refused('garmin_key_expired')), contains('expired'));
    expect(
      garminKeyError(_refused('garmin_unavailable', 502)),
      contains("Garmin couldn't check the key"),
    );
    expect(
      garminKeyError(_refused('server_key_missing', 503)),
      contains('admin'),
    );
    expect(
      garminKeyError(const NetworkException('connection')),
      contains("couldn't reach the server"),
    );
  });

  group('Connect', () {
    testWidgets('a permission opens what it is for, and asks when allowed', (
      tester,
    ) async {
      _tall(tester);
      final asked = <Set<HealthDataType>>[];
      await tester.pumpWidget(
        _app(
          ConnectScreen(
            state: sampleConnect,
            now: sampleNow,
            onRequest: asked.add,
          ),
        ),
      );
      expect(find.text(HealthPermission.cycle.why), findsNothing);
      await tester.tap(find.text('Menstrual cycle'));
      await tester.pump();
      expect(find.text(HealthPermission.cycle.why), findsOneWidget);
      await tester.tap(find.text('Allow'));
      expect(asked, [HealthPermission.cycle.types]);

      // An allowed one explains itself without asking again.
      await tester.tap(find.text('Nutrition'));
      await tester.pump();
      expect(find.text(HealthPermission.nutrition.why), findsOneWidget);
      expect(find.text('Allow'), findsOneWidget);
    });

    testWidgets('opened from the health store, every explanation shows', (
      tester,
    ) async {
      _tall(tester);
      await tester.pumpWidget(
        _app(
          ConnectScreen(state: sampleConnect, now: sampleNow, explain: true),
        ),
      );
      for (final p in HealthPermission.values) {
        expect(find.text(p.why), findsOneWidget);
      }
    });

    testWidgets('with nothing connected, each source offers to connect', (
      tester,
    ) async {
      _tall(tester);
      final asked = <Set<HealthDataType>>[];
      var garmin = 0;
      await tester.pumpWidget(
        _app(
          ConnectScreen(
            state: const ConnectState(
              health: HealthAccess(status: HealthStoreStatus.available),
            ),
            now: sampleNow,
            onRequest: asked.add,
            onGarmin: () => garmin++,
          ),
        ),
      );
      expect(find.text('Calibrating baselines'.toUpperCase()), findsNothing);
      expect(find.text('About you'.toUpperCase()), findsNothing);
      expect(find.text('Connected'), findsNothing);
      expect(find.text('Not asked'), findsNWidgets(6));

      await tester.tap(find.text('Add key'));
      expect(garmin, 1);
      await tester.tap(find.text('Connect').first);
      await tester.tap(find.text('Connect').last);
      expect(asked, [HealthPermission.everyday, HealthPermission.macroFactor]);
      expect(
        HealthPermission.everyday,
        isNot(contains(HealthDataType.menstruationFlow)),
      );
    });

    testWidgets(
      'a phone with no health store says so and lists no permissions',
      (tester) async {
        _tall(tester);
        await tester.pumpWidget(
          _app(
            ConnectScreen(
              state: const ConnectState(
                health: HealthAccess(status: HealthStoreStatus.unavailable),
              ),
              now: sampleNow,
            ),
          ),
        );
        expect(find.text('Not on this phone'), findsOneWidget);
        expect(
          find.text('Health Connect permissions'.toUpperCase()),
          findsNothing,
        );
      },
    );

    testWidgets('an expiring or expired key shows on the Garmin row', (
      tester,
    ) async {
      _tall(tester);
      ConnectState with_(GarminKeyExpiry expiry) => ConnectState(
        garmin: sampleGarmin(expiry: expiry),
        health: sampleConnect.health,
      );
      await tester.pumpWidget(
        _app(
          ConnectScreen(state: with_(GarminKeyExpiry.expiring), now: sampleNow),
        ),
      );
      expect(find.text('Key expiring'), findsOneWidget);
      await tester.pumpWidget(
        _app(
          ConnectScreen(
            key: UniqueKey(),
            state: with_(GarminKeyExpiry.expired),
            now: sampleNow,
          ),
        ),
      );
      expect(find.text('Key expired'), findsOneWidget);
    });

    testWidgets('about you shows what is known, weight in the chosen unit', (
      tester,
    ) async {
      _tall(tester);
      await tester.pumpWidget(
        _app(
          ConnectScreen(
            state: ConnectState(
              health: sampleConnect.health,
              bodyWeightKg: 78.4,
              pounds: true,
            ),
            now: sampleNow,
          ),
        ),
      );
      expect(find.text('172.8'), findsOneWidget);
      expect(find.text('lb'), findsOneWidget);
      expect(find.text('Your latest weigh-in'), findsOneWidget);
      expect(find.text('Max heart rate'), findsNothing);
      expect(find.text('Sleep goal'), findsNothing);
    });

    testWidgets('on iOS the health store is Apple Health', (tester) async {
      _tall(tester);
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      try {
        await tester.pumpWidget(
          _app(ConnectScreen(state: sampleConnect, now: sampleNow)),
        );
        expect(find.text('Apple Health'), findsOneWidget);
        expect(find.text('Health Connect'), findsNothing);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  });

  group('Garmin key sheet', () {
    testWidgets('saves a pasted key and shows it by its last 4 characters', (
      tester,
    ) async {
      _tall(tester);
      final saved = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async => call.method == 'Clipboard.getData'
            ? {'text': '  $sampleKey\n'}
            : null,
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await tester.pumpWidget(
        _app(
          Scaffold(
            body: GarminKeySheet(
              status: const GarminStatus(connected: false),
              now: sampleNow,
              save: (key) async {
                saved.add(key);
                return sampleGarmin();
              },
            ),
          ),
        ),
      );
      await tester.tap(find.text('Save key'));
      await tester.pump();
      expect(find.text('Paste your Personal API key first.'), findsOneWidget);
      expect(saved, isEmpty);

      await tester.tap(find.text('Paste'));
      await tester.pump();
      await tester.tap(find.text('Save key'));
      await tester.pumpAndSettle();
      expect(saved, [sampleKey]);
      expect(find.text('Garmin connected'), findsOneWidget);
      expect(find.text('•••• 7Q2X'), findsOneWidget);
      expect(find.text('Since 9 Dec'), findsOneWidget);
      expect(find.text('6 min ago'), findsOneWidget);
      expect(find.textContaining(sampleKey), findsNothing);
    });

    testWidgets('a refused key stays in the field with the reason', (
      tester,
    ) async {
      _tall(tester);
      await tester.pumpWidget(
        _app(
          Scaffold(
            body: GarminKeySheet(
              status: const GarminStatus(connected: false),
              now: sampleNow,
              save: (key) async => throw _refused('garmin_key_rejected'),
            ),
          ),
        ),
      );
      await tester.enterText(find.byType(TextField), 'not-a-real-key');
      await tester.tap(find.text('Save key'));
      await tester.pumpAndSettle();
      expect(
        find.textContaining("Garmin didn't accept this key"),
        findsOneWidget,
      );
      expect(find.text('not-a-real-key'), findsOneWidget);

      // Typing clears the reason.
      await tester.enterText(find.byType(TextField), 'not-a-real-key2');
      await tester.pump();
      expect(find.textContaining("Garmin didn't accept"), findsNothing);
    });

    testWidgets('replacing goes back to the field; cancelling returns', (
      tester,
    ) async {
      _tall(tester);
      await tester.pumpWidget(
        _app(
          Scaffold(
            body: GarminKeySheet(
              status: sampleGarmin(expiry: GarminKeyExpiry.expiring),
              now: sampleNow,
            ),
          ),
        ),
      );
      expect(find.text('Your key expires in 12 days'), findsOneWidget);
      expect(find.text('30 Dec 2026'), findsOneWidget);
      await tester.tap(find.text('Replace key'));
      await tester.pump();
      expect(find.text('Add your Garmin key'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      expect(find.text('Garmin connected'), findsOneWidget);
    });

    testWidgets('disconnecting deletes the key and closes the sheet', (
      tester,
    ) async {
      _tall(tester);
      var disconnected = 0, closed = 0;
      await tester.pumpWidget(
        _app(
          Scaffold(
            body: GarminKeySheet(
              status: sampleGarmin(),
              now: sampleNow,
              disconnect: () async => disconnected++,
              onClose: () => closed++,
            ),
          ),
        ),
      );
      await tester.tap(find.text('Disconnect Garmin'));
      await tester.pumpAndSettle();
      expect((disconnected, closed), (1, 1));
    });
  });

  group('the controller', () {
    late TestClock clock;
    late FakePulseServer server;
    late _FakeHealth health;
    late MemoryJsonStore store;
    late ProviderContainer container;
    late bool garminConnected;

    http.Response json(Object body, [int status = 200]) => http.Response(
      jsonEncode(body),
      status,
      headers: {'content-type': 'application/json'},
    );

    setUp(() async {
      clock = TestClock();
      server = FakePulseServer(now: clock.call);
      health = _FakeHealth();
      store = MemoryJsonStore();
      garminConnected = false;
      server.route = (request, account) {
        final path = request.url.path;
        if (path == '/api/v1/garmin' && request.method == 'GET') {
          return json(
            garminConnected
                ? sampleGarmin().toJson()
                : const GarminStatus(connected: false).toJson(),
          );
        }
        if (path == '/api/v1/garmin/key' && request.method == 'PUT') {
          final key = (jsonDecode(request.body) as Map)['key'] as String;
          if (!key.startsWith('gpk_')) {
            return json({
              'code': 'garmin_key_rejected',
              'message': 'Garmin refused the key.',
              'request_id': 'req-2',
            }, 422);
          }
          garminConnected = true;
          return json(sampleGarmin().toJson());
        }
        if (path == '/api/v1/garmin/key' && request.method == 'DELETE') {
          garminConnected = false;
          return http.Response('', 204);
        }
        if (path == '/api/v1/routines') return json({'routines': []});
        return null;
      };
      container = ProviderContainer(
        overrides: [
          httpClientProvider.overrideWithValue(server.client),
          sessionStoreProvider.overrideWithValue(MemorySessionStore()),
          jsonStoreProvider.overrideWithValue(store),
          clockProvider.overrideWithValue(clock.call),
          deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
          healthStoreProvider.overrideWithValue(health),
        ],
      );
      final auth = container.read(authProvider.notifier);
      await auth.chooseServer('pulse.example.com');
      await auth.signIn(email: 'runner@example.com', password: 'correct horse');
    });
    tearDown(() => container.dispose());

    test('loads the sources, leaving out what the server lacks', () async {
      health.granted = {HealthDataType.nutrition};
      final sub = container.listen(connectProvider, (_, _) {});
      addTearDown(sub.close);
      final state = await container.read(connectProvider.future);
      expect(state.garminConnected, isFalse);
      expect(state.health.connected, isTrue);
      expect(state.macroFactorConnected, isTrue);
      expect(state.routines, 0);
      expect(state.maxHr, isNull);
      expect(state.connectedCount, 2);
    });

    test('saves and disconnects the Garmin key', () async {
      final sub = container.listen(connectProvider, (_, _) {});
      addTearDown(sub.close);
      await container.read(connectProvider.future);
      final controller = container.read(connectProvider.notifier);

      await expectLater(
        controller.saveGarminKey('wrong'),
        throwsA(
          isA<ApiException>().having(
            (e) => e.code,
            'code',
            'garmin_key_rejected',
          ),
        ),
      );
      expect(container.read(connectProvider).value!.garminConnected, isFalse);

      await controller.saveGarminKey('  $sampleKey ');
      final put = server.requests.lastWhere((r) => r.method == 'PUT');
      expect(jsonDecode(put.body), {'key': sampleKey});
      expect(container.read(connectProvider).value!.garminConnected, isTrue);

      await controller.disconnectGarmin();
      expect(container.read(connectProvider).value!.garminConnected, isFalse);
      expect(garminConnected, isFalse);
    });

    test('remembers what it asked the phone for, granted or not', () async {
      health.deny = {HealthDataType.menstruationFlow};
      final sub = container.listen(connectProvider, (_, _) {});
      addTearDown(sub.close);
      await container.read(connectProvider.future);
      await container
          .read(connectProvider.notifier)
          .requestHealth(HealthPermission.cycle.types);
      final health0 = container.read(connectProvider).value!.health;
      expect(health.requested, [HealthPermission.cycle.types]);
      expect(health0.stateOf(HealthPermission.cycle), PermissionState.partly);
      expect(health0.stateOf(HealthPermission.sleep), PermissionState.notAsked);
      expect(
        await store.read(ConnectController.askedKey),
        unorderedEquals(['menstruation_period', 'menstruation_flow']),
      );

      // A new load reads them back.
      container.invalidate(connectProvider);
      final again = await container.read(connectProvider.future);
      expect(again.health.asked, HealthPermission.cycle.types);
    });
  });
}
