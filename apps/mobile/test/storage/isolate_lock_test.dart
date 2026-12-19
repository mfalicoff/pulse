import 'dart:async';
import 'dart:isolate';
import 'dart:ui' show IsolateNameServer;

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/storage/isolate_lock.dart';

void main() {
  var n = 0;
  late String name;
  setUp(() => name = 'test.lock.${n++}');

  test('only one holder at a time', () async {
    final lock = NamedIsolateLock(name);
    final release = Completer<void>();
    final first = lock.tryRun(() async {
      await release.future;
      return 1;
    });
    await pumpEventQueue();
    expect(await NamedIsolateLock(name).tryRun(() async => 2), isNull);
    release.complete();
    expect(await first, 1);
    expect(await NamedIsolateLock(name).tryRun(() async => 3), 3);
  });

  test('run waits for the holder, then runs', () async {
    final release = Completer<void>();
    final order = <String>[];
    final first = NamedIsolateLock(name).run(() async {
      order.add('first');
      await release.future;
      order.add('first done');
    });
    await pumpEventQueue();
    final second = NamedIsolateLock(name).run(() async => order.add('second'));
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(order, ['first']);
    release.complete();
    await Future.wait([first, second]);
    expect(order, ['first', 'first done', 'second']);
  });

  test('run gives up after its timeout', () async {
    final release = Completer<void>();
    final first = NamedIsolateLock(name).run(() => release.future);
    await pumpEventQueue();
    await expectLater(
      NamedIsolateLock(name)
          .run(() async {}, timeout: const Duration(milliseconds: 100)),
      throwsA(isA<TimeoutException>()),
    );
    release.complete();
    await first;
  });

  test('the lock is released when the body throws', () async {
    await expectLater(
      NamedIsolateLock(name).tryRun<void>(() async => throw StateError('x')),
      throwsStateError,
    );
    expect(await NamedIsolateLock(name).tryRun(() async => 1), 1);
  });

  test('a lock left by an isolate that died is taken over', () async {
    final dead = ReceivePort();
    expect(IsolateNameServer.registerPortWithName(dead.sendPort, name), isTrue);
    dead.close();
    final lock = NamedIsolateLock(
      name,
      pingTimeout: const Duration(milliseconds: 50),
    );
    expect(await lock.tryRun(() async => 1), 1);
    expect(IsolateNameServer.lookupPortByName(name), isNull);
  });

  test('another isolate sees the lock held', () async {
    final release = Completer<void>();
    final held = NamedIsolateLock(name).tryRun(() => release.future);
    await pumpEventQueue();
    final lockName = name;
    final other = await compute(_tryInAnotherIsolate, lockName);
    expect(other, isNull);
    release.complete();
    await held;
    expect(await compute(_tryInAnotherIsolate, lockName), 'ran');
  });
}

/// Runs in a fresh isolate, as the background task does.
Future<String?> _tryInAnotherIsolate(String name) =>
    NamedIsolateLock(name).tryRun(() async => 'ran');
