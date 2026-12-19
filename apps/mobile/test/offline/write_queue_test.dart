import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/offline/write_queue.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;
  late MemoryJsonStore store;
  late ProviderContainer container;

  /// Check-ins the invented server accepted, in order, with their account.
  late List<(String?, Object?)> accepted;

  /// What the check-in route answers; null accepts.
  int? answer;

  WriteQueue queue() => container.read(writeQueueProvider);

  setUp(() async {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    sessions = MemorySessionStore();
    store = MemoryJsonStore();
    accepted = [];
    answer = null;
    server.route = (request, account) {
      if (request.url.path != '/api/v1/check-ins') return null;
      if (account == null) return http.Response('', 401);
      if (answer case final status?) {
        return http.Response(
          jsonEncode({
            'code': status == 400 ? 'invalid_request' : 'unavailable',
            'message': 'Refused.',
            'request_id': 'req-test',
          }),
          status,
        );
      }
      accepted.add((account, jsonDecode(request.body)));
      return http.Response('', 204);
    };
    container = testContainer(
      server: server,
      clock: clock,
      sessions: sessions,
      store: store,
    );
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  });
  tearDown(() => container.dispose());

  test('sends a write straight away when online', () async {
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'energy': 4});
    await queue().flush();

    expect(accepted.single.$1, 'acct-1');
    expect(accepted.single.$2, {'energy': 4});
    expect(await queue().pending(), isEmpty);
  });

  test(
    'every attempt at a write carries its id as the Idempotency-Key',
    () async {
      answer = 503;
      final write = await queue().enqueue(
        'POST',
        '/api/v1/check-ins',
        body: {'energy': 4},
      );
      await queue().flush();
      answer = null;
      await queue().flush(ignoreBackoff: true);

      final attempts = server.requests
          .where((r) => r.url.path == '/api/v1/check-ins')
          .map((r) => r.headers['idempotency-key'])
          .toList();
      expect(attempts, [write.id, write.id]);
      expect(write.id, matches(RegExp(r'^[0-9a-f]{32}$')));
      expect(accepted, hasLength(1));
    },
  );

  test('keeps writes made offline and sends them in order later', () async {
    server.offline = true;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 2});
    await queue().flush();

    final waiting = await queue().pending();
    expect(waiting.map((w) => w.body), [
      {'n': 1},
      {'n': 2},
    ]);
    expect(waiting.first.attempts, greaterThan(0));
    expect(waiting.first.nextAttemptAt, isNotNull);

    server.offline = false;
    await queue().flush(ignoreBackoff: true);

    expect(accepted.map((a) => a.$2), [
      {'n': 1},
      {'n': 2},
    ]);
    expect(await queue().pending(), isEmpty);
  });

  test('waits out the backoff unless the app just opened', () async {
    server.offline = true;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    server.offline = false;

    await queue().flush();
    expect(accepted, isEmpty);

    clock.advance(WriteQueue.backoff(5));
    await queue().flush();
    expect(accepted, hasLength(1));
  });

  test('retries when the server is unavailable', () async {
    answer = 503;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    expect(await queue().pending(), hasLength(1));

    answer = null;
    await queue().flush(ignoreBackoff: true);
    expect(accepted, hasLength(1));
  });

  test('drops a write the server refuses for good, and remembers it', () async {
    answer = 400;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();

    expect(await queue().pending(), isEmpty);
    final rejected = await queue().rejected();
    expect(rejected.single.code, 'invalid_request');
    expect(rejected.single.statusCode, 400);
    expect(
      jsonEncode(store.values[WriteQueue.rejectedKey]),
      isNot(contains('"n"')),
    );
  });

  test('survives a restart of the app', () async {
    server.offline = true;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    container.dispose();

    server.offline = false;
    container = testContainer(
      server: server,
      clock: clock,
      sessions: sessions,
      store: store,
    );
    expect(await queue().pending(), hasLength(1));
    await queue().flush(ignoreBackoff: true);
    expect(accepted, hasLength(1));
  });

  test("never sends one account's writes as another", () async {
    server.offline = true;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    server.offline = false;

    final auth = container.read(authProvider.notifier);
    await auth.expire();
    await auth.signIn(email: 'swimmer@example.com', password: 'battery staple');
    await queue().flush(ignoreBackoff: true);

    expect(accepted, isEmpty);
    expect(await queue().pending(), isEmpty);
  });

  test('keeps the writes when the same account signs in again', () async {
    server.offline = true;
    await queue().enqueue('POST', '/api/v1/check-ins', body: {'n': 1});
    await queue().flush();
    server.offline = false;

    final auth = container.read(authProvider.notifier);
    await auth.expire();
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
    await queue().flush(ignoreBackoff: true);

    expect(accepted.single.$1, 'acct-1');
    expect(accepted.single.$2, {'n': 1});
  });

  test('needs a signed-in account', () async {
    await container.read(authProvider.notifier).signOut();
    await expectLater(
      queue().enqueue('POST', '/api/v1/check-ins'),
      throwsA(isA<NotSignedInException>()),
    );
  });

  test('the backoff doubles up to a cap', () {
    expect(WriteQueue.backoff(1), WriteQueue.firstBackoff);
    expect(WriteQueue.backoff(2), WriteQueue.firstBackoff * 2);
    expect(WriteQueue.backoff(3), WriteQueue.firstBackoff * 4);
    expect(WriteQueue.backoff(100), WriteQueue.maxBackoff);
  });
}
