import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/offline/day_cache.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;
  late MemoryJsonStore store;
  late ProviderContainer container;

  AuthController auth() => container.read(authProvider.notifier);
  Future<AuthState> state() => container.read(authProvider.future);

  setUp(() {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    sessions = MemorySessionStore();
    store = MemoryJsonStore();
    container = testContainer(
      server: server,
      clock: clock,
      sessions: sessions,
      store: store,
    );
  });
  tearDown(() => container.dispose());

  Future<void> signIn() async {
    await auth().chooseServer('pulse.example.com');
    await auth().signIn(
      email: ' runner@example.com ',
      password: 'correct horse',
    );
  }

  group('choosing a server', () {
    test('checks it is a Pulse server and remembers the address', () async {
      server.setupRequired = true;
      final status = await auth().chooseServer('Pulse.Example.com/');

      expect(status.setupRequired, isTrue);
      expect((await state()).server, Uri.parse('https://pulse.example.com'));
      expect(
        store.values[AuthController.serverKey],
        'https://pulse.example.com',
      );
      expect(
        server.requests.single.url.toString(),
        'https://pulse.example.com/api/v1/server',
      );
    });

    test('the address is remembered across launches', () async {
      await auth().chooseServer('pulse.example.com');
      final next = testContainer(
        server: server,
        clock: clock,
        sessions: sessions,
        store: store,
      );
      addTearDown(next.dispose);

      final restored = await next.read(authProvider.future);
      expect(restored.server, Uri.parse('https://pulse.example.com'));
      expect(restored.signedIn, isFalse);
    });

    test('refuses something that is not a Pulse server', () async {
      server.notPulse = true;
      await expectLater(
        auth().chooseServer('pulse.example.com'),
        throwsA(isA<NotPulseServerException>()),
      );
      expect((await state()).server, isNull);
    });

    test('a proxy error is worth retrying, not a wrong address', () async {
      server.unavailable = true;
      await expectLater(
        auth().chooseServer('pulse.example.com'),
        throwsA(
          isA<ApiException>().having((e) => e.isTransient, 'transient', isTrue),
        ),
      );
    });

    test('refuses an address that cannot be one', () async {
      await expectLater(
        auth().chooseServer('ftp://pulse.example.com'),
        throwsA(isA<ServerAddressException>()),
      );
      expect(server.requests, isEmpty);
    });

    test('says when nothing answers', () async {
      server.offline = true;
      await expectLater(
        auth().chooseServer('pulse.example.com'),
        throwsA(isA<NetworkException>()),
      );
      expect((await state()).server, isNull);
    });
  });

  group('signing in', () {
    test('stores the tokens in the secure store', () async {
      await signIn();

      final current = await state();
      expect(current.signedIn, isTrue);
      expect(current.account!.id, 'acct-1');
      expect(sessions.session!.session.refreshToken, startsWith('refresh-'));
      expect(sessions.session!.server, Uri.parse('https://pulse.example.com'));
      final body = server.requests.last.body;
      expect(body, contains('"email":"runner@example.com"'));
      expect(body, contains('"device_name":"Test phone"'));
    });

    test('a wrong password is invalid_credentials', () async {
      await auth().chooseServer('pulse.example.com');
      await expectLater(
        auth().signIn(email: 'runner@example.com', password: 'wrong'),
        throwsA(
          isA<ApiException>().having(
            (e) => e.code,
            'code',
            'invalid_credentials',
          ),
        ),
      );
      expect((await state()).signedIn, isFalse);
      expect(sessions.session, isNull);
    });

    test('stays signed in across launches', () async {
      await signIn();
      final next = testContainer(
        server: server,
        clock: clock,
        sessions: sessions,
        store: store,
      );
      addTearDown(next.dispose);

      final restored = await next.read(authProvider.future);
      expect(restored.signedIn, isTrue);
      expect(await next.read(apiProvider).getMe(), isA<Account>());
    });

    test('needs a server first', () async {
      await expectLater(
        auth().signIn(email: 'runner@example.com', password: 'correct horse'),
        throwsStateError,
      );
    });
  });

  group('creating an account', () {
    test('with an invite code', () async {
      await auth().chooseServer('pulse.example.com');
      await auth().register(
        email: 'cyclist@example.com',
        password: 'a long passphrase',
        inviteCode: ' ABCD-EFGH-JKMN-PQRS ',
      );
      expect((await state()).account!.email, 'cyclist@example.com');
    });

    test('the first account needs no invite', () async {
      server.setupRequired = true;
      await auth().chooseServer('pulse.example.com');
      await auth().register(
        email: 'admin@example.com',
        password: 'a long passphrase',
        inviteCode: '',
      );
      expect(server.requests.last.body, isNot(contains('invite_code')));
      expect((await state()).signedIn, isTrue);
    });

    test('a used invite is invalid_invite', () async {
      await auth().chooseServer('pulse.example.com');
      await expectLater(
        auth().register(
          email: 'cyclist@example.com',
          password: 'a long passphrase',
          inviteCode: 'ZZZZ-ZZZZ-ZZZZ-ZZZZ',
        ),
        throwsA(
          isA<ApiException>().having((e) => e.code, 'code', 'invalid_invite'),
        ),
      );
    });
  });

  group('renewing the access token', () {
    test('sends the access token while it is valid', () async {
      await signIn();
      final token = sessions.session!.session.accessToken;
      await container.read(apiProvider).getMe();

      expect(server.requests.last.headers['authorization'], 'Bearer $token');
      expect(server.refreshCalls, 0);
    });

    test('renews it before it expires, without the caller noticing', () async {
      await signIn();
      final before = sessions.session!.session;
      clock.advance(const Duration(minutes: 14, seconds: 30));

      await container.read(apiProvider).getMe();

      expect(server.refreshCalls, 1);
      final after = sessions.session!.session;
      expect(after.accessToken, isNot(before.accessToken));
      expect(after.refreshToken, isNot(before.refreshToken));
      expect(
        server.requests.last.headers['authorization'],
        'Bearer ${after.accessToken}',
      );
    });

    test('renews it once and retries when the server refuses it', () async {
      await signIn();
      server.expireAccessTokens();

      final me = await container.read(apiProvider).getMe();

      expect(me.id, 'acct-1');
      expect(server.refreshCalls, 1);
    });

    group('with the background upload in another isolate', () {
      // A second container on the same token store stands in for the background task's isolate.
      late ProviderContainer background;
      setUp(() {
        background = testContainer(
          server: server,
          clock: clock,
          sessions: sessions,
          store: store,
        );
      });
      tearDown(() => background.dispose());

      test('the app uses tokens the other isolate renewed', () async {
        await signIn();
        await container.read(apiProvider).getMe(); // Loads the tokens here.
        clock.advance(const Duration(minutes: 20));

        await background.read(apiProvider).getMe();
        expect(server.refreshCalls, 1);
        await container.read(apiProvider).getMe();

        // Renewing again with the used refresh token would have revoked the device.
        expect(server.refreshCalls, 1);
        expect((await state()).signedIn, isTrue);
        expect(
          server.requests.last.headers['authorization'],
          'Bearer ${sessions.session!.session.accessToken}',
        );
      });

      test('the app renews with the latest refresh token', () async {
        await signIn();
        await container.read(apiProvider).getMe();
        clock.advance(const Duration(minutes: 20));
        await background.read(apiProvider).getMe();
        clock.advance(const Duration(minutes: 20));

        await container.read(apiProvider).getMe();

        expect(server.refreshCalls, 2);
        expect((await state()).signedIn, isTrue);
        await background.read(apiProvider).getMe();
        expect((await background.read(authProvider.future)).signedIn, isTrue);
      });

      test(
        'the app signs out when the other isolate found the session expired',
        () async {
          await signIn();
          await container.read(apiProvider).getMe();
          server
            ..revokeAll()
            ..expireAccessTokens();
          await expectLater(
            background.read(apiProvider).getMe(),
            throwsA(isA<SessionExpiredException>()),
          );
          final refreshes = server.refreshCalls;

          await expectLater(
            container.read(apiProvider).getMe(),
            throwsA(isA<SessionExpiredException>()),
          );
          expect(server.refreshCalls, refreshes);
          expect((await state()).signedIn, isFalse);
        },
      );
    });

    test('concurrent requests share one renewal', () async {
      await signIn();
      clock.advance(const Duration(minutes: 20));

      final api = container.read(apiProvider);
      await Future.wait([api.getMe(), api.getMe(), api.listDevices()]);

      // A second refresh with the same token would revoke the device.
      expect(server.refreshCalls, 1);
      expect((await state()).signedIn, isTrue);
    });

    test('signs out when the server refuses the refresh token', () async {
      await signIn();
      server
        ..revokeAll()
        ..expireAccessTokens();

      await expectLater(
        container.read(apiProvider).getMe(),
        throwsA(isA<SessionExpiredException>()),
      );
      final current = await state();
      expect(current.signedIn, isFalse);
      expect(current.sessionExpired, isTrue);
      expect(current.server, Uri.parse('https://pulse.example.com'));
      expect(sessions.session, isNull);
    });

    test('signs out when the refresh token has expired', () async {
      await signIn();
      clock.advance(const Duration(days: 61));

      await expectLater(
        container.read(apiProvider).getMe(),
        throwsA(isA<SessionExpiredException>()),
      );
      expect(server.refreshCalls, 0);
      expect((await state()).sessionExpired, isTrue);
    });

    test('stays signed in when renewal cannot reach the server', () async {
      await signIn();
      final before = sessions.session!.session.refreshToken;
      clock.advance(const Duration(minutes: 20));
      server.offline = true;

      await expectLater(
        container.read(apiProvider).getMe(),
        throwsA(isA<NetworkException>()),
      );
      expect((await state()).signedIn, isTrue);
      expect(sessions.session!.session.refreshToken, before);

      server.offline = false;
      expect((await container.read(apiProvider).getMe()).id, 'acct-1');
    });

    test('stays signed in when the server is briefly unavailable', () async {
      await signIn();
      clock.advance(const Duration(minutes: 20));
      server.unavailable = true;

      await expectLater(
        container.read(apiProvider).getMe(),
        throwsA(isA<ApiException>().having((e) => e.statusCode, 'status', 503)),
      );
      expect((await state()).signedIn, isTrue);
    });

    test('without a session, an authenticated request is refused', () async {
      await auth().chooseServer('pulse.example.com');
      await expectLater(
        container.read(apiProvider).getMe(),
        throwsA(isA<NotSignedInException>()),
      );
    });
  });

  group('signing out', () {
    test(
      'revokes the device and forgets the tokens and offline data',
      () async {
        await signIn();
        final deviceId = sessions.session!.session.deviceId;
        await container
            .read(dayCacheProvider)
            .fetch(
              view: CachedView.today,
              accountId: 'acct-1',
              day: '2026-03-02',
              load: () async => {'recovery': 71},
            );

        await auth().signOut();

        expect(
          server.requests.any(
            (r) =>
                r.method == 'DELETE' &&
                r.url.path == '/api/v1/devices/$deviceId',
          ),
          isTrue,
        );
        final current = await state();
        expect(current.signedIn, isFalse);
        expect(current.sessionExpired, isFalse);
        expect(current.server, Uri.parse('https://pulse.example.com'));
        expect(sessions.session, isNull);
        expect(store.values[CachedView.today.storeKey], isNull);
      },
    );

    test('works offline', () async {
      await signIn();
      server.offline = true;

      await auth().signOut();

      expect((await state()).signedIn, isFalse);
      expect(sessions.session, isNull);
    });
  });
}
