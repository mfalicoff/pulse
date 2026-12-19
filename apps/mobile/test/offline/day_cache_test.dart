import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/offline/day_cache.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late MemoryJsonStore store;
  late DayCache cache;

  setUp(() {
    clock = TestClock();
    store = MemoryJsonStore();
    cache = DayCache(store, clock.call);
  });

  Future<Map<String, dynamic>> offline() async =>
      throw const NetworkException('connection');

  test('caches the day it fetched', () async {
    final day = await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: () async => {'recovery': 71},
    );
    expect(day.fromCache, isFalse);
    expect(day.fetchedAt, clock.value);

    clock.advance(const Duration(hours: 3));
    final cached = await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: offline,
    );
    expect(cached.fromCache, isTrue);
    expect(cached.data, {'recovery': 71});
    expect(cached.fetchedAt, DateTime.utc(2026, 3, 2, 6, 15));
  });

  test(
    'offline, shows the last fetched day even if it is an earlier one',
    () async {
      await cache.fetch(
        accountId: 'acct-1',
        day: '2026-03-01',
        load: () async => {'recovery': 64},
      );
      final cached = await cache.fetch(
        accountId: 'acct-1',
        day: '2026-03-02',
        load: offline,
      );
      expect(cached.day, '2026-03-01');
    },
  );

  test('falls back when the server is unavailable', () async {
    await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: () async => {'recovery': 71},
    );
    final cached = await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: () async => throw ApiException.fromResponse(ApiResponse(502, '')),
    );
    expect(cached.fromCache, isTrue);
  });

  test('a refusal is not hidden behind the cache', () async {
    await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: () async => {'recovery': 71},
    );
    await expectLater(
      cache.fetch(
        accountId: 'acct-1',
        day: '2026-03-02',
        load: () async => throw ApiException.fromResponse(ApiResponse(404, '')),
      ),
      throwsA(isA<ApiException>()),
    );
  });

  test('with nothing cached, the network error comes through', () async {
    await expectLater(
      cache.fetch(accountId: 'acct-1', day: '2026-03-02', load: offline),
      throwsA(isA<NetworkException>()),
    );
  });

  test("never shows one account's day to another", () async {
    await cache.fetch(
      accountId: 'acct-1',
      day: '2026-03-02',
      load: () async => {'recovery': 71},
    );
    expect(await cache.read('acct-2'), isNull);

    await cache.retainOnly('acct-1');
    expect(await cache.read('acct-1'), isNotNull);
    await cache.retainOnly('acct-2');
    expect(await cache.read('acct-1'), isNull);
  });
}
