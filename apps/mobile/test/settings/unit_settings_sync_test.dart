// The units kept on the server, with the phone's copy as a cache: read from the server once signed in, each change
// sent, a change made offline sent later, and another account's change never sent. Every setting and account is
// invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/api/api.g.dart' as api;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/preferences.dart';
import 'package:pulse/storage/isolate_lock.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

class _OpenLock implements IsolateLock {
  @override
  Future<T> run<T>(Future<T> Function() body, {Duration? timeout}) => body();

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) => body();
}

http.Response _json(int status, Object? body) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json'},
);

const _serverUnits = {
  'distance': 'mi',
  'weight': 'kg',
  'temperature': 'f',
  'pool': 'm',
  'week_start': 'sunday',
  'clock': '24h',
};

/// [_serverUnits] as the phone holds them.
const _fromServer = UnitSettings(
  distance: UnitPair.imperial,
  temperature: UnitPair.imperial,
  weekStartsSunday: true,
);

void main() {
  late FakePulseServer server;
  late MemoryJsonStore store;
  late ProviderContainer container;
  late List<Object?> saved;
  late Map<String, Object?> unitsOnServer;

  setUp(() {
    final clock = TestClock();
    server = FakePulseServer(now: clock.call);
    store = MemoryJsonStore();
    saved = [];
    unitsOnServer = Map.of(_serverUnits);
    server.route = (request, account) {
      final path = request.url.path;
      if (!path.startsWith('/api/v1/settings')) return null;
      if (account == null) return http.Response('', 401);
      switch ((request.method, path)) {
        case ('GET', '/api/v1/settings'):
          return _json(200, {'units': unitsOnServer});
        case ('PUT', '/api/v1/settings/units'):
          final body = jsonDecode(request.body) as Map<String, Object?>;
          saved.add(body);
          unitsOnServer = body;
          return _json(200, body);
      }
      return null;
    };
    container = ProviderContainer(
      overrides: [
        httpClientProvider.overrideWithValue(server.client),
        sessionStoreProvider.overrideWithValue(MemorySessionStore()),
        jsonStoreProvider.overrideWithValue(store),
        clockProvider.overrideWithValue(clock.call),
        deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
        sessionLockProvider.overrideWithValue(_OpenLock()),
      ],
    );
  });

  tearDown(() => container.dispose());

  Future<void> signIn() async {
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  }

  Future<UnitSettings> settled() async {
    await container.read(unitSettingsProvider.future);
    // The refresh from the server runs after the copy is read.
    await pumpEventQueue();
    return container.read(unitSettingsProvider).value!;
  }

  test('map to and from the API both ways', () {
    const custom = UnitSettings(
      weight: UnitPair.imperial,
      pool: UnitPair.imperial,
      clock12h: true,
    );
    for (final u in [UnitSettings.metric, UnitSettings.imperial, custom]) {
      expect(UnitSettings.fromApi(u.toApi()), u);
    }
    expect(UnitSettings.imperial.toApi().toJson(), {
      'distance': 'mi',
      'weight': 'lb',
      'temperature': 'f',
      'pool': 'yd',
      'week_start': 'sunday',
      'clock': '12h',
    });
    expect(
      UnitSettings.fromApi(api.UnitSettings.fromJson(_serverUnits)),
      _fromServer,
    );
  });

  test('are the server\'s once signed in, kept as a copy', () async {
    await signIn();
    expect(await settled(), _fromServer);
    expect(
      UnitSettings.fromJson(store.values[UnitSettingsController.key]),
      _fromServer,
    );
  });

  test('a change is sent to the server', () async {
    await signIn();
    await settled();
    await container
        .read(unitSettingsProvider.notifier)
        .set(UnitSettings.imperial);
    expect(saved.single, UnitSettings.imperial.toApi().toJson());
    expect(
      (store.values[UnitSettingsController.key]
          as Map)[ServerCopyController.unsentField],
      isFalse,
    );
  });

  test('a change made offline goes the next time they are read', () async {
    await signIn();
    await settled();
    server.offline = true;
    await container
        .read(unitSettingsProvider.notifier)
        .set(UnitSettings.metric);
    expect(saved, isEmpty);
    server.offline = false;

    container.invalidate(unitSettingsProvider);
    expect(await settled(), UnitSettings.metric, reason: 'the copy stands');
    expect(saved.single, UnitSettings.metric.toApi().toJson());
  });

  test('stay on the phone when signed out', () async {
    expect(await settled(), UnitSettings.metric);
    await container
        .read(unitSettingsProvider.notifier)
        .set(UnitSettings.imperial);
    expect(saved, isEmpty);
    expect(
      UnitSettings.fromJson(store.values[UnitSettingsController.key]),
      UnitSettings.imperial,
    );
  });

  test('another account\'s unsent change is not sent', () async {
    store.values[UnitSettingsController.key] = {
      ...UnitSettings.imperial.toJson(),
      ServerCopyController.accountField: 'acct-2',
      ServerCopyController.unsentField: true,
    };
    await signIn();
    expect(await settled(), _fromServer, reason: 'this account\'s');
    expect(saved, isEmpty);
  });

  test('a copy from before the server held them is sent once', () async {
    // What the phone kept before units moved to the server: no account, no unsent mark.
    store.values[UnitSettingsController.key] = UnitSettings.imperial.toJson();
    await signIn();
    expect(await settled(), UnitSettings.imperial, reason: 'the user\'s');
    expect(saved.single, UnitSettings.imperial.toApi().toJson());

    // Now marked sent: the next read takes the server's.
    unitsOnServer = Map.of(_serverUnits);
    container.invalidate(unitSettingsProvider);
    expect(await settled(), _fromServer);
    expect(saved, hasLength(1));
  });
}
