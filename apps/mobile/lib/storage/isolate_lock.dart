/// A lock shared by the isolates of the app's process: the app's own and the background upload's (WorkManager on
/// Android, BGTaskScheduler on iOS), which run side by side and share the tokens and the upload's anchors.
library;

import 'dart:async';
import 'dart:isolate';
import 'dart:ui' show IsolateNameServer;

/// Runs code while holding a named lock.
abstract interface class IsolateLock {
  /// Waits for the lock, up to [timeout], then runs [body] holding it. Throws [TimeoutException] when another
  /// holder keeps it longer.
  Future<T> run<T>(Future<T> Function() body, {Duration timeout});

  /// Runs [body] holding the lock if nobody holds it, and returns null without running it otherwise.
  Future<T?> tryRun<T>(Future<T> Function() body);
}

/// An [IsolateLock] on [IsolateNameServer]: holding it is having a port registered under its name, which only one
/// isolate at a time can. The holder answers pings, so a lock left by an isolate that died (the system stopped a
/// background task mid-way) is taken over instead of blocking the process. Not re-entrant: a holder that asks again
/// waits for itself.
class NamedIsolateLock implements IsolateLock {
  NamedIsolateLock(this.name, {this.pingTimeout = const Duration(seconds: 3)});

  final String name;

  /// How long a holder has to answer before its lock is treated as abandoned.
  final Duration pingTimeout;

  @override
  Future<T> run<T>(
    Future<T> Function() body, {
    Duration timeout = const Duration(seconds: 30),
  }) async {
    final deadline = DateTime.now().add(timeout);
    var wait = const Duration(milliseconds: 20);
    while (true) {
      final held = await _tryHold(body);
      if (held != null) return held.$1;
      if (DateTime.now().isAfter(deadline)) {
        throw TimeoutException('lock $name held elsewhere', timeout);
      }
      await Future<void>.delayed(wait);
      if (wait < const Duration(milliseconds: 500)) wait *= 2;
    }
  }

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) async =>
      (await _tryHold(body))?.$1;

  /// Runs [body] holding the lock and returns its value in a record, or null when another isolate holds it.
  Future<(T,)?> _tryHold<T>(Future<T> Function() body) async {
    for (var attempt = 0; attempt < 2; attempt++) {
      final port = ReceivePort();
      if (IsolateNameServer.registerPortWithName(port.sendPort, name)) {
        return (await _hold(body, port),);
      }
      port.close();
      final holder = IsolateNameServer.lookupPortByName(name);
      if (holder != null && await _alive(holder)) return null;
      // Released meanwhile, or abandoned: take it over and try once more.
      if (holder != null &&
          IsolateNameServer.lookupPortByName(name) == holder) {
        IsolateNameServer.removePortNameMapping(name);
      }
    }
    return null;
  }

  Future<T> _hold<T>(Future<T> Function() body, ReceivePort port) async {
    port.listen((message) {
      if (message is SendPort) message.send(true);
    });
    try {
      return await body();
    } finally {
      if (IsolateNameServer.lookupPortByName(name) == port.sendPort) {
        IsolateNameServer.removePortNameMapping(name);
      }
      port.close();
    }
  }

  Future<bool> _alive(SendPort holder) async {
    final reply = ReceivePort();
    try {
      holder.send(reply.sendPort);
      return await reply.first.timeout(pingTimeout, onTimeout: () => false)
          as bool;
    } finally {
      reply.close();
    }
  }
}
