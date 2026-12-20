// The server's notifications shown on the phone, and the notification settings kept on the server. Every
// notification, setting and account is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/notifications/server_notifications.dart';
import 'package:pulse/settings/preferences.dart';
import 'package:pulse/storage/isolate_lock.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

class FakeNotifier implements LocalNotifier {
  final shown = <({int id, String title, String body, String payload})>[];
  final failing = <String>{};
  int permissionRequests = 0;

  @override
  Future<void> show({
    required int id,
    required String title,
    required String body,
    required String payload,
    List<NotificationAction> actions = const [],
  }) async {
    if (failing.contains(title)) throw StateError('not shown');
    shown.add((id: id, title: title, body: body, payload: payload));
  }

  @override
  bool get supportsActions => false;

  @override
  Stream<String> get taps => const Stream.empty();

  @override
  Future<String?> launchPayload() async => null;

  @override
  Future<bool> requestPermission() async {
    permissionRequests++;
    return true;
  }
}

class _OpenLock implements IsolateLock {
  bool held = false;

  @override
  Future<T> run<T>(Future<T> Function() body, {Duration? timeout}) => body();

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) async => held ? null : body();
}

Map<String, Object?> notification(String id, {String? target}) => {
  'id': id,
  'kind': 'garmin',
  'title': 'Invented title $id',
  'body': 'Invented body',
  'target': ?target,
  'created_at': '2026-03-02T06:00:00Z',
};

http.Response json(int status, Object? body) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json'},
);

const serverSettings = {
  'which_routine': true,
  'morning_recovery': false,
  'check_in_reminder': true,
  'check_in_time': '06:45',
  'garmin': true,
  'quiet_hours': true,
  'quiet_from': '23:00',
  'quiet_to': '07:00',
};

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemoryJsonStore store;
  late FakeNotifier notifier;
  late _OpenLock lock;
  late ProviderContainer container;
  late List<Map<String, Object?>> pending;
  late List<Object?> delivered;
  late List<String> opened;
  late List<Object?> savedSettings;
  late Map<String, Object?> settingsOnServer;

  ProviderContainer newContainer() => ProviderContainer(
    overrides: [
      httpClientProvider.overrideWithValue(server.client),
      sessionStoreProvider.overrideWithValue(MemorySessionStore()),
      jsonStoreProvider.overrideWithValue(store),
      clockProvider.overrideWithValue(clock.call),
      deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
      sessionLockProvider.overrideWithValue(_OpenLock()),
      localNotifierProvider.overrideWithValue(notifier),
      serverNotificationsLockProvider.overrideWithValue(lock),
    ],
  );

  Future<void> signIn() async {
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  }

  ServerNotifications notifications() =>
      container.read(serverNotificationsProvider);

  setUp(() {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    store = MemoryJsonStore();
    notifier = FakeNotifier();
    lock = _OpenLock();
    pending = [];
    delivered = [];
    opened = [];
    savedSettings = [];
    settingsOnServer = Map.of(serverSettings);
    server.route = (request, account) {
      final path = request.url.path;
      if (!path.startsWith('/api/v1/notification')) return null;
      if (account == null) return http.Response('', 401);
      switch ((request.method, path)) {
        case ('GET', '/api/v1/notifications/pending'):
          return json(200, {'notifications': pending});
        case ('POST', '/api/v1/notifications/delivered'):
          delivered.add(jsonDecode(request.body));
          return http.Response('', 204);
        case ('GET', '/api/v1/notification-settings'):
          return json(200, settingsOnServer);
        case ('PUT', '/api/v1/notification-settings'):
          final body = jsonDecode(request.body) as Map<String, Object?>;
          savedSettings.add(body);
          settingsOnServer = body;
          return json(200, body);
      }
      final open = RegExp(r'^/api/v1/notifications/([^/]+)/opened$')
          .firstMatch(path);
      if (request.method == 'POST' && open != null) {
        opened.add(open[1]!);
        return json(200, {
          ...notification(open[1]!),
          'opened_at': '2026-03-02T06:20:00Z',
        });
      }
      return null;
    };
    container = newContainer();
  });

  tearDown(() => container.dispose());

  group('ServerNotifications', () {
    test(
      'shows what is pending, then tells the server, with the phone\'s offset',
      () async {
        await signIn();
        pending = [
          notification('n-1', target: '/connect'),
          notification('n-2'),
        ];
        expect(await notifications().deliver(), 2);

        expect(notifier.shown.map((n) => n.title), [
          'Invented title n-1',
          'Invented title n-2',
        ]);
        expect(
          NotificationPayload.decode(notifier.shown.first.payload)?.target,
          '/connect',
        );
        expect(
          NotificationPayload.decode(notifier.shown[1].payload)?.target,
          '/',
        );
        expect(
          notifier.shown.first.id,
          ServerNotifications.notificationId('n-1'),
        );
        expect(delivered, [
          {
            'ids': ['n-1', 'n-2'],
          },
        ]);
        final asked = server.requests.lastWhere(
          (r) => r.url.path == '/api/v1/notifications/pending',
        );
        expect(
          asked.url.queryParameters['utc_offset_min'],
          '${clock().timeZoneOffset.inMinutes}',
        );
      },
    );

    test('reports only the ones the phone could show', () async {
      await signIn();
      pending = [notification('n-1'), notification('n-2')];
      notifier.failing.add('Invented title n-1');
      expect(await notifications().deliver(), 1);
      expect(delivered, [
        {
          'ids': ['n-2'],
        },
      ]);
    });

    test('shows nothing and sends nothing when nothing is pending', () async {
      await signIn();
      expect(await notifications().deliver(), 0);
      expect(notifier.shown, isEmpty);
      expect(delivered, isEmpty);
    });

    test('waits when offline, signed out or running elsewhere', () async {
      pending = [notification('n-1')];
      expect(await notifications().deliver(), 0, reason: 'signed out');
      await signIn();
      lock.held = true;
      expect(await notifications().deliver(), 0, reason: 'running elsewhere');
      lock.held = false;
      server.offline = true;
      expect(await notifications().deliver(), 0, reason: 'offline');
      expect(notifier.shown, isEmpty);
      server.offline = false;
      expect(await notifications().deliver(), 1);
    });

    test(
      'a tap tells the server and opens the notification\'s route',
      () async {
        await signIn();
        final payload = const NotificationPayload('n-7', '/connect').encode();
        expect(await notifications().open(payload), '/connect');
        expect(opened, ['n-7']);
        // Offline, the route still opens.
        server.offline = true;
        expect(await notifications().open(payload), '/connect');
        expect(await notifications().open('not json'), isNull);
        expect(await notifications().open('{"id": 3}'), isNull);
        // A notification the phone raised itself only opens its route.
        expect(
          await notifications().open(
            const NotificationPayload.route('/settings/export').encode(),
          ),
          '/settings/export',
        );
        expect(opened, ['n-7']);
      },
    );

    test('only opens the app\'s own routes', () {
      for (final target in [
        'https://example.com',
        '//example.com',
        'connect',
      ]) {
        final payload = jsonEncode({'id': 'n-1', 'target': target});
        expect(
          NotificationPayload.decode(payload)?.target,
          '/',
          reason: target,
        );
      }
    });

    test('a notification keeps the same id on the phone, within 31 bits', () {
      final id = ServerNotifications.notificationId(
        '3f2b1c9e-0000-4000-8000-000000000001',
      );
      expect(
        ServerNotifications.notificationId(
          '3f2b1c9e-0000-4000-8000-000000000001',
        ),
        id,
      );
      expect(id, inInclusiveRange(0, 0x7fffffff));
      expect(ServerNotifications.notificationId('another'), isNot(id));
    });

    test('asks for permission once', () async {
      await notifications().askPermissionOnce();
      await notifications().askPermissionOnce();
      expect(notifier.permissionRequests, 1);
    });
  });

  group('Notification settings', () {
    Future<NotificationSettings> settled() async {
      await container.read(notificationSettingsProvider.future);
      // The refresh from the server runs after the copy is read.
      await pumpEventQueue();
      return container.read(notificationSettingsProvider).value!;
    }

    test('are the server\'s once signed in, kept as a copy', () async {
      await signIn();
      final s = await settled();
      expect(s.morningRecovery, isFalse);
      expect(s.checkInAt, const TimeOfDay(hour: 6, minute: 45));
      expect(
        NotificationSettings.fromJson(
          store.values[NotificationSettingsController.key],
        ),
        s,
      );
    });

    test('a change is sent to the server', () async {
      await signIn();
      final s = await settled();
      await container
          .read(notificationSettingsProvider.notifier)
          .set(s.copyWith(garmin: false));
      expect(savedSettings.single, {...serverSettings, 'garmin': false});
      expect(
        (store.values[NotificationSettingsController.key]
            as Map)[NotificationSettingsController.unsentField],
        isFalse,
      );
    });

    test('a change made offline goes the next time they are read', () async {
      await signIn();
      final s = await settled();
      server.offline = true;
      await container
          .read(notificationSettingsProvider.notifier)
          .set(s.copyWith(quietHours: false));
      expect(savedSettings, isEmpty);
      server.offline = false;

      container.invalidate(notificationSettingsProvider);
      final again = await settled();
      expect(again.quietHours, isFalse, reason: 'the copy stands');
      expect((savedSettings.single! as Map)['quiet_hours'], false);
    });

    test('stay on the phone when signed out', () async {
      final s = await settled();
      expect(s, const NotificationSettings());
      await container
          .read(notificationSettingsProvider.notifier)
          .set(s.copyWith(whichRoutine: false));
      expect(savedSettings, isEmpty);
      expect(
        NotificationSettings.fromJson(
          store.values[NotificationSettingsController.key],
        ).whichRoutine,
        isFalse,
      );
    });

    test('another account\'s unsent change is not sent', () async {
      store.values[NotificationSettingsController.key] = {
        ...const NotificationSettings(garmin: false).toJson(),
        NotificationSettingsController.accountField: 'acct-2',
        NotificationSettingsController.unsentField: true,
      };
      await signIn();
      final s = await settled();
      expect(savedSettings, isEmpty);
      expect(s.garmin, isTrue, reason: 'the server\'s, for this account');
    });
  });

  test('the payload holds the id and route only', () {
    final payload = const NotificationPayload('n-1', '/connect').encode();
    expect(jsonDecode(payload), {'id': 'n-1', 'target': '/connect'});
  });
}
