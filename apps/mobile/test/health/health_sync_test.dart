import 'dart:async';
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/health/background_sync.dart';
import 'package:pulse/health/health_sync.dart';
import 'package:pulse/storage/isolate_lock.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse_health/pulse_health.dart';

import '../support/fake_server.dart';

/// An invented weight record: the values are made up.
Map<String, dynamic> weight(String id, {double kg = 70.5}) => {
  'record_id': id,
  'kind': 'weight',
  'start': '2026-03-01T07:00:00Z',
  'utc_offset_min': 60,
  'origin': 'com.example.scale',
  'weight': {'kg': kg},
};

Map<String, dynamic> steps(String id) => {
  'record_id': id,
  'kind': 'steps',
  'start': '2026-03-01T07:00:00Z',
  'end': '2026-03-01T08:00:00Z',
  'utc_offset_min': 60,
  'steps': {'count': 1200},
};

/// A health store that answers from scripted pages, per type, keyed by the anchor read from ('' for none).
class FakeHealthStore implements PulseHealth {
  HealthStoreStatus storeStatus = HealthStoreStatus.available;
  Set<HealthDataType> granted = {HealthDataType.weight};
  final pages = <HealthDataType, Map<String, HealthPage>>{};

  /// Errors to throw instead of a page, keyed like [pages]; each is thrown once.
  final errors = <HealthDataType, Map<String, String>>{};

  final reads = <(HealthDataType, String?, DateTime)>[];

  /// The anchors the app said it saved, in order.
  final saved = <String>[];

  void page(
    HealthDataType type,
    String? from,
    String to, {
    List<Map<String, dynamic>> samples = const [],
    List<String> deleted = const [],
    bool hasMore = false,
  }) {
    (pages[type] ??= {})[from ?? ''] = HealthPage(
      samples: samples,
      deletedRecordIds: deleted,
      anchor: to,
      hasMore: hasMore,
    );
  }

  @override
  Future<HealthStoreStatus> status() async => storeStatus;

  @override
  Future<Set<HealthDataType>> grantedTypes() async => granted;

  @override
  Future<Set<HealthDataType>> requestPermissions(
    Set<HealthDataType> types,
  ) async => granted;

  @override
  Future<void> anchorSaved(String anchor) async => saved.add(anchor);

  @override
  Future<HealthPage> read(
    HealthDataType type, {
    String? anchor,
    required DateTime since,
  }) async {
    reads.add((type, anchor, since));
    if (errors[type]?.remove(anchor ?? '') case final code?) {
      throw HealthStoreException(code);
    }
    return pages[type]?[anchor ?? ''] ??
        HealthPage(
          samples: const [],
          deletedRecordIds: const [],
          anchor: anchor ?? 'empty',
          hasMore: false,
        );
  }
}

/// A lock someone else holds.
class HeldLock implements IsolateLock {
  @override
  Future<T> run<T>(Future<T> Function() body, {Duration? timeout}) =>
      throw TimeoutException('held');

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) async => null;
}

/// A lock in memory, for one test isolate.
class MemoryLock implements IsolateLock {
  bool held = false;

  @override
  Future<T> run<T>(Future<T> Function() body, {Duration? timeout}) async =>
      (await tryRun(body)) as T;

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) async {
    if (held) return null;
    held = true;
    try {
      return await body();
    } finally {
      held = false;
    }
  }
}

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;
  late MemoryJsonStore store;
  late FakeHealthStore health;
  late ProviderContainer container;

  /// Batches the invented server accepted, with their account.
  late List<(String?, Map<String, dynamic>)> uploads;

  /// What the upload route answers; null accepts.
  int? answer;

  ProviderContainer newContainer({IsolateLock? lock}) => ProviderContainer(
    overrides: [
      httpClientProvider.overrideWithValue(server.client),
      sessionStoreProvider.overrideWithValue(sessions),
      jsonStoreProvider.overrideWithValue(store),
      clockProvider.overrideWithValue(clock.call),
      deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
      healthStoreProvider.overrideWithValue(health),
      healthSourceProvider.overrideWithValue(HealthSource.healthConnect),
      healthSyncLockProvider.overrideWithValue(lock ?? MemoryLock()),
      sessionLockProvider.overrideWithValue(MemoryLock()),
    ],
  );

  HealthSync sync() => container.read(healthSyncProvider);

  Future<void> signIn(String email, String password) async {
    final auth = container.read(authProvider.notifier);
    if ((await auth.current()).server == null) {
      await auth.chooseServer('pulse.example.com');
    }
    await auth.signIn(email: email, password: password);
  }

  List<String> uploadedIds() => [
    for (final (_, body) in uploads)
      for (final s in body['samples'] as List<dynamic>)
        (s as Map<String, dynamic>)['record_id'] as String,
  ];

  setUp(() async {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    sessions = MemorySessionStore();
    store = MemoryJsonStore();
    health = FakeHealthStore();
    uploads = [];
    answer = null;
    server.route = (request, account) {
      if (request.url.path != '/api/v1/health/samples') return null;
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
      final body = jsonDecode(request.body) as Map<String, dynamic>;
      uploads.add((account, body));
      return http.Response(
        jsonEncode({
          'stored': (body['samples'] as List<dynamic>).length,
          'updated': 0,
          'unchanged': 0,
          'deleted':
              (body['deleted_record_ids'] as List<dynamic>?)?.length ?? 0,
          'rejected': <Object>[],
        }),
        200,
        headers: {'content-type': 'application/json'},
      );
    };
    container = newContainer();
    await signIn('runner@example.com', 'correct horse');
  });
  tearDown(() => container.dispose());

  test(
    'the first upload reads the last 30 days and saves where it stopped',
    () async {
      health.page(
        HealthDataType.weight,
        null,
        'w1',
        samples: [weight('w-a'), weight('w-b')],
      );

      expect(await sync().run(), HealthSyncOutcome.done);

      final (type, anchor, since) = health.reads.single;
      expect(type, HealthDataType.weight);
      expect(anchor, isNull);
      expect(since, clock.value.subtract(const Duration(days: 30)));
      final (account, body) = uploads.single;
      expect(account, 'acct-1');
      expect(body['source'], 'health_connect');
      expect(uploadedIds(), ['w-a', 'w-b']);
      final first = (body['samples'] as List<dynamic>).first as Map;
      expect(
        DateTime.parse(first['start'] as String),
        DateTime.utc(2026, 3, 1, 7),
      );
      expect(first['utc_offset_min'], 60);
      expect(first['origin'], 'com.example.scale');
      expect(first['weight'], {'kg': 70.5});

      final saved =
          await store.read(HealthSync.stateKey) as Map<String, dynamic>;
      expect(saved['account_id'], 'acct-1');
      expect(saved['anchors'], {'weight': 'w1'});
    },
  );

  test('the next upload continues from the saved anchor', () async {
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
    health.page(
      HealthDataType.weight,
      'w1',
      'w2',
      samples: [weight('w-a', kg: 70.1)],
      deleted: ['w-old'],
    );
    await sync().run();
    await sync().run();

    expect(health.reads.map((r) => r.$2), [null, 'w1']);
    expect(uploadedIds(), ['w-a', 'w-a']);
    expect(uploads.last.$2['deleted_record_ids'], ['w-old']);
    expect((await store.read(HealthSync.stateKey) as Map)['anchors'], {
      'weight': 'w2',
    });
  });

  test('pages are read until there are no more', () async {
    health.page(
      HealthDataType.weight,
      null,
      'p1',
      samples: [weight('w-a')],
      hasMore: true,
    );
    health.page(HealthDataType.weight, 'p1', 'p2', samples: [weight('w-b')]);

    expect(await sync().run(), HealthSyncOutcome.done);
    expect(uploadedIds(), ['w-a', 'w-b']);
    expect(health.reads.map((r) => r.$2), [null, 'p1']);
    // Each anchor is reported once saved, so the platform can prune what it kept for the pages before it.
    expect(health.saved, ['p1', 'p2']);
  });

  test('each allowed type is read, and only those', () async {
    health.granted = {HealthDataType.weight, HealthDataType.steps};
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
    health.page(HealthDataType.steps, null, 's1', samples: [steps('s-a')]);

    await sync().run();

    expect(health.reads.map((r) => r.$1).toSet(), {
      HealthDataType.weight,
      HealthDataType.steps,
    });
    expect(uploadedIds(), ['w-a', 's-a']);
    expect((await store.read(HealthSync.stateKey) as Map)['anchors'], {
      'weight': 'w1',
      'steps': 's1',
    });
  });

  test('offline, the anchor stays and the page is sent next time', () async {
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
    server.offline = true;

    expect(await sync().run(), HealthSyncOutcome.retryLater);
    expect(await store.read(HealthSync.stateKey), isNull);
    // Not saved, so not reported: the page is read again, deletions included.
    expect(health.saved, isEmpty);

    server.offline = false;
    expect(await sync().run(), HealthSyncOutcome.done);
    expect(uploadedIds(), ['w-a']);
    expect(health.saved, ['w1']);
  });

  test('a server error leaves the anchor for the next run', () async {
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
    answer = 503;

    expect(await sync().run(), HealthSyncOutcome.retryLater);
    expect(await store.read(HealthSync.stateKey), isNull);
  });

  test(
    'a batch the server refuses whole is skipped, not retried forever',
    () async {
      health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
      answer = 400;

      expect(await sync().run(), HealthSyncOutcome.done);
      expect((await store.read(HealthSync.stateKey) as Map)['anchors'], {
        'weight': 'w1',
      });
    },
  );

  test('an expired anchor reads the window again', () async {
    await store.write(HealthSync.stateKey, {
      'account_id': 'acct-1',
      'source': 'health_connect',
      'anchors': {'weight': 'stale'},
    });
    health.errors[HealthDataType.weight] = {
      'stale': HealthStoreException.anchorExpired,
    };
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);

    expect(await sync().run(), HealthSyncOutcome.done);
    expect(health.reads.map((r) => r.$2), ['stale', null]);
    expect(uploadedIds(), ['w-a']);
  });

  test('a type that can\'t be read now is skipped and the rest go', () async {
    health.granted = {HealthDataType.weight, HealthDataType.steps};
    health.errors[HealthDataType.weight] = {
      '': HealthStoreException.permissionDenied,
    };
    health.page(HealthDataType.steps, null, 's1', samples: [steps('s-a')]);

    expect(await sync().run(), HealthSyncOutcome.done);
    expect(uploadedIds(), ['s-a']);
    expect((await store.read(HealthSync.stateKey) as Map)['anchors'], {
      'steps': 's1',
    });
  });

  test(
    'nothing is read when signed out, without a store, or with nothing allowed',
    () async {
      health.storeStatus = HealthStoreStatus.unavailable;
      expect(await sync().run(), HealthSyncOutcome.idle);

      health.storeStatus = HealthStoreStatus.available;
      health.granted = {};
      expect(await sync().run(), HealthSyncOutcome.idle);

      health.granted = {HealthDataType.weight};
      await container.read(authProvider.notifier).signOut();
      expect(await sync().run(), HealthSyncOutcome.idle);
      expect(health.reads, isEmpty);
    },
  );

  test(
    'an upload running elsewhere makes this one wait for next time',
    () async {
      container.dispose();
      container = newContainer(lock: HeldLock());
      expect(await sync().run(), HealthSyncOutcome.busy);
      expect(health.reads, isEmpty);
    },
  );

  test('concurrent runs in one isolate share one upload', () async {
    health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
    final outcomes = await Future.wait([sync().run(), sync().run()]);
    expect(outcomes, [HealthSyncOutcome.done, HealthSyncOutcome.done]);
    expect(uploads, hasLength(1));
  });

  test(
    'signing out forgets the anchors, and another account starts afresh',
    () async {
      health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
      await sync().run();
      await container.read(authProvider.notifier).signOut();
      expect(await store.read(HealthSync.stateKey), isNull);

      // Anchors left by another account are not used either.
      await store.write(HealthSync.stateKey, {
        'account_id': 'acct-1',
        'source': 'health_connect',
        'anchors': {'weight': 'w1'},
      });
      await signIn('swimmer@example.com', 'battery staple');
      await sync().run();
      expect(health.reads.last.$2, isNull);
      expect(uploads.last.$1, 'acct-2');
    },
  );

  group('batches', () {
    HealthPage pageOf(
      List<Map<String, dynamic>> samples, [
      List<String> deleted = const [],
    ]) => HealthPage(
      samples: samples,
      deletedRecordIds: deleted,
      anchor: 'a',
      hasMore: false,
    );

    test('keep to 1000 samples each', () {
      final batches = HealthSync.batches(
        HealthSource.healthConnect,
        pageOf([for (var i = 0; i < 2500; i++) weight('w-$i')]),
      );
      expect(batches.map((b) => b.samples.length), [1000, 1000, 500]);
    });

    test('keep under the size limit', () {
      Map<String, dynamic> night(String id) => {
        ...steps(id),
        'kind': 'sleep',
        'steps': null,
        'sleep': {
          'stages': [
            for (var i = 0; i < 500; i++)
              {
                'stage': 'light',
                'start': '2026-03-01T00:00:00Z',
                'end': '2026-03-01T00:01:00Z',
              },
          ],
        },
      }..remove('steps');
      final batches = HealthSync.batches(
        HealthSource.healthConnect,
        pageOf([for (var i = 0; i < 100; i++) night('n-$i')]),
      );
      expect(batches.length, greaterThan(1));
      for (final b in batches) {
        expect(
          utf8.encode(jsonEncode(b.toJson())).length,
          lessThan(2 * 1024 * 1024),
        );
      }
      expect(batches.fold<int>(0, (n, b) => n + b.samples.length), 100);
    });

    test('send deletions after the samples, 1000 at a time', () {
      final batches = HealthSync.batches(
        HealthSource.healthConnect,
        pageOf([weight('w-a')], [for (var i = 0; i < 1500; i++) 'd-$i']),
      );
      expect(batches.map((b) => b.samples.length), [1, 0]);
      expect(batches.map((b) => b.deletedRecordIds?.length), [1000, 500]);
    });

    test('leave out samples that are not in the contract\'s shape', () {
      final batches = HealthSync.batches(
        HealthSource.healthConnect,
        pageOf([
          weight('w-a'),
          {'record_id': 'x', 'kind': 'mood'},
        ]),
      );
      expect(batches.single.samples.map((s) => s.recordId), ['w-a']);
    });

    test('are none for an empty page', () {
      expect(
        HealthSync.batches(HealthSource.healthConnect, pageOf([])),
        isEmpty,
      );
    });
  });

  test(
    'the background task reports a retry when the upload stops early',
    () async {
      health.page(HealthDataType.weight, null, 'w1', samples: [weight('w-a')]);
      final overrides = [
        httpClientProvider.overrideWithValue(server.client),
        sessionStoreProvider.overrideWithValue(sessions),
        jsonStoreProvider.overrideWithValue(store),
        clockProvider.overrideWithValue(clock.call),
        healthStoreProvider.overrideWithValue(health),
        healthSourceProvider.overrideWithValue(HealthSource.healthConnect),
        healthSyncLockProvider.overrideWithValue(MemoryLock()),
        sessionLockProvider.overrideWithValue(MemoryLock()),
      ];
      server.offline = true;
      expect(await runBackgroundSync(overrides: overrides), isFalse);
      server.offline = false;
      expect(await runBackgroundSync(overrides: overrides), isTrue);
      expect(uploadedIds(), ['w-a']);
    },
  );
}
