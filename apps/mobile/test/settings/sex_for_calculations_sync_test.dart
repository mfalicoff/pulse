// The sex for calculations kept on the server, with the phone's copy as a cache: not set until the server says
// otherwise (and from a server too old to hold it), each change sent, a change made offline sent later. Every setting
// and account is invented.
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

const _units = {
  'distance': 'km',
  'weight': 'kg',
  'temperature': 'c',
  'pool': 'm',
  'week_start': 'monday',
  'clock': '24h',
};

void main() {
  late FakePulseServer server;
  late MemoryJsonStore store;
  late ProviderContainer container;
  late List<Object?> saved;
  // Null: a server that doesn't send the calculations section.
  late Map<String, Object?>? onServer;

  setUp(() {
    final clock = TestClock();
    server = FakePulseServer(now: clock.call);
    store = MemoryJsonStore();
    saved = [];
    onServer = {'sex': 'female'};
    server.route = (request, account) {
      final path = request.url.path;
      if (!path.startsWith('/api/v1/settings')) return null;
      if (account == null) return http.Response('', 401);
      switch ((request.method, path)) {
        case ('GET', '/api/v1/settings'):
          return _json(200, {'units': _units, 'calculations': ?onServer});
        case ('PUT', '/api/v1/settings/calculations'):
          final body = jsonDecode(request.body) as Map<String, Object?>;
          saved.add(body);
          onServer = body;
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

  Future<api.SexForCalculations> settled() async {
    await container.read(sexForCalculationsProvider.future);
    // The refresh from the server runs after the copy is read.
    await pumpEventQueue();
    return container.read(sexForCalculationsProvider).value!;
  }

  test('is not set until the server says otherwise', () async {
    expect(await settled(), api.SexForCalculations.notSet);
    container.invalidate(sexForCalculationsProvider);
    await signIn();
    expect(await settled(), api.SexForCalculations.female);
  });

  test('is not set from a server too old to hold it', () async {
    onServer = null;
    await signIn();
    expect(await settled(), api.SexForCalculations.notSet);
  });

  test('a change is sent, and one made offline goes later', () async {
    await signIn();
    await settled();
    await container
        .read(sexForCalculationsProvider.notifier)
        .set(api.SexForCalculations.male);
    expect(saved, [
      {'sex': 'male'},
    ]);

    server.offline = true;
    await container
        .read(sexForCalculationsProvider.notifier)
        .set(api.SexForCalculations.notSet);
    expect(saved, hasLength(1));
    server.offline = false;
    container.invalidate(sexForCalculationsProvider);
    expect(await settled(), api.SexForCalculations.notSet);
    expect(saved.last, {'sex': 'not_set'});
  });

  test('labels each choice as the settings row does', () {
    expect(api.SexForCalculations.values.map((s) => s.label), [
      'Male',
      'Female',
      'Not set',
    ]);
  });
}
