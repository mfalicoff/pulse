/// Writes (check-ins, routine taps) that wait for the server. Each one is kept on the phone until the server accepts
/// it, and retried in order, with backoff, when the app opens, comes back to the foreground, or the backoff ends.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../storage/json_store.dart';

final writeQueueProvider = Provider<WriteQueue>((ref) {
  final auth = ref.read(authProvider.notifier);
  final queue = WriteQueue(
    store: ref.watch(jsonStoreProvider),
    transport: ref.watch(apiTransportProvider),
    now: ref.watch(clockProvider),
    accountId: () async => (await auth.current()).account?.id,
  );
  ref.onDispose(queue.dispose);
  return queue;
});

/// A write waiting for the server.
class PendingWrite {
  const PendingWrite({
    required this.id,
    required this.accountId,
    required this.method,
    required this.path,
    required this.body,
    required this.createdAt,
    this.attempts = 0,
    this.nextAttemptAt,
  });

  factory PendingWrite.fromJson(Map<String, dynamic> json) => PendingWrite(
    id: json['id'] as String,
    accountId: json['account_id'] as String,
    method: json['method'] as String,
    path: json['path'] as String,
    body: json['body'],
    createdAt: DateTime.parse(json['created_at'] as String),
    attempts: json['attempts'] as int,
    nextAttemptAt: json['next_attempt_at'] == null
        ? null
        : DateTime.parse(json['next_attempt_at'] as String),
  );

  final String id;

  /// The account that made it. It is only ever sent while that account is signed in.
  final String accountId;
  final String method;

  /// The `/api/v1` path, as in the contract.
  final String path;
  final Object? body;
  final DateTime createdAt;

  /// Failed attempts so far.
  final int attempts;

  /// Not sent before this time; null when it may go now.
  final DateTime? nextAttemptAt;

  PendingWrite retried(DateTime at) => PendingWrite(
    id: id,
    accountId: accountId,
    method: method,
    path: path,
    body: body,
    createdAt: createdAt,
    attempts: attempts + 1,
    nextAttemptAt: at,
  );

  Map<String, dynamic> toJson() => {
    'id': id,
    'account_id': accountId,
    'method': method,
    'path': path,
    'body': body,
    'created_at': createdAt.toUtc().toIso8601String(),
    'attempts': attempts,
    'next_attempt_at': nextAttemptAt?.toUtc().toIso8601String(),
  };
}

/// A write the server refused for good (a `4xx` other than `401`, `408` and `429`), so it was dropped. The body is
/// not kept.
class RejectedWrite {
  const RejectedWrite({
    required this.id,
    required this.accountId,
    required this.method,
    required this.path,
    required this.statusCode,
    required this.code,
    required this.rejectedAt,
  });

  factory RejectedWrite.fromJson(Map<String, dynamic> json) => RejectedWrite(
    id: json['id'] as String,
    accountId: json['account_id'] as String,
    method: json['method'] as String,
    path: json['path'] as String,
    statusCode: json['status'] as int,
    code: json['code'] as String,
    rejectedAt: DateTime.parse(json['rejected_at'] as String),
  );

  final String id;
  final String accountId;
  final String method;
  final String path;
  final int statusCode;

  /// The contract's error code.
  final String code;
  final DateTime rejectedAt;

  Map<String, dynamic> toJson() => {
    'id': id,
    'account_id': accountId,
    'method': method,
    'path': path,
    'status': statusCode,
    'code': code,
    'rejected_at': rejectedAt.toUtc().toIso8601String(),
  };
}

class WriteQueue {
  WriteQueue({
    required this._store,
    required this._transport,
    required this._now,
    required this._accountId,
    math.Random? random,
  }) : _random = random ?? math.Random.secure();

  static const pendingKey = 'write_queue';
  static const rejectedKey = 'write_queue_rejected';

  /// The wait after the first failed attempt. It doubles with each failure, up to [maxBackoff].
  static const firstBackoff = Duration(seconds: 5);
  static const maxBackoff = Duration(minutes: 15);

  /// How many rejected writes are remembered.
  static const maxRejected = 20;

  final JsonStore _store;
  final ApiTransport _transport;
  final DateTime Function() _now;
  final Future<String?> Function() _accountId;
  final math.Random _random;

  List<PendingWrite>? _pending;
  List<RejectedWrite>? _rejected;
  Future<List<PendingWrite>>? _pendingLoad;
  Future<List<RejectedWrite>>? _rejectedLoad;
  Future<void> _saving = Future.value();
  Future<void>? _flushing;
  Timer? _timer;
  bool _disposed = false;

  /// The writes waiting for the server, oldest first, for the signed-in account.
  Future<List<PendingWrite>> pending() async {
    final account = await _accountId();
    return [
      for (final w in await _loadPending())
        if (w.accountId == account) w,
    ];
  }

  /// The writes the server refused, newest last, for the signed-in account.
  Future<List<RejectedWrite>> rejected() async {
    final account = await _accountId();
    return [
      for (final w in await _loadRejected())
        if (w.accountId == account) w,
    ];
  }

  /// Queues a write for the signed-in account and starts sending. Throws [NotSignedInException].
  Future<PendingWrite> enqueue(
    String method,
    String path, {
    Object? body,
  }) async {
    final account = await _accountId();
    if (account == null) throw const NotSignedInException();
    final write = PendingWrite(
      id: _newId(),
      accountId: account,
      method: method,
      path: path,
      body: body,
      createdAt: _now().toUtc(),
    );
    (await _loadPending()).add(write);
    await _save();
    unawaited(flush());
    return write;
  }

  /// Sends the waiting writes of the signed-in account, oldest first. It stops at the first one that can't be sent
  /// yet, so writes reach the server in the order they were made. A write still in its backoff waits, unless
  /// [ignoreBackoff] (the app just opened or came back, so the network may be back too). Concurrent calls share one
  /// run.
  Future<void> flush({bool ignoreBackoff = false}) =>
      _flushing ??= _flush(ignoreBackoff).whenComplete(() => _flushing = null);

  Future<void> _flush(bool ignoreBackoff) async {
    if (_disposed) return;
    final account = await _accountId();
    if (account == null) return;
    final pending = await _loadPending();
    for (final write in [...pending.where((w) => w.accountId == account)]) {
      final now = _now();
      if (write.nextAttemptAt case final at?
          when !ignoreBackoff && at.isAfter(now)) {
        break;
      }
      final ApiResponse response;
      try {
        response = await _transport.send(
          ApiRequest(
            write.method,
            write.path,
            // Every attempt carries the write's id, so the server applies a retried write once.
            headers: {'Idempotency-Key': write.id},
            body: write.body,
          ),
        );
      } on NetworkException {
        await _retryLater(write);
        break;
      } on NotSignedInException {
        break;
      } on SessionExpiredException {
        break;
      }
      if (response.isSuccess) {
        pending.removeWhere((w) => w.id == write.id);
        await _save();
        continue;
      }
      final error = ApiException.fromResponse(response);
      if (error.isTransient) {
        await _retryLater(write);
        break;
      }
      if (response.statusCode == 401) {
        break; // Signed out; sent after the next sign-in.
      }
      pending.removeWhere((w) => w.id == write.id);
      final rejected = await _loadRejected();
      rejected.add(
        RejectedWrite(
          id: write.id,
          accountId: write.accountId,
          method: write.method,
          path: write.path,
          statusCode: response.statusCode,
          code: error.code,
          rejectedAt: now.toUtc(),
        ),
      );
      if (rejected.length > maxRejected) {
        rejected.removeRange(0, rejected.length - maxRejected);
      }
      await _save();
    }
    _schedule(account);
  }

  Future<void> _retryLater(PendingWrite write) async {
    final pending = await _loadPending();
    final i = pending.indexWhere((w) => w.id == write.id);
    if (i < 0) return;
    pending[i] = write.retried(_now().add(backoff(write.attempts + 1)));
    await _save();
  }

  /// The wait after [attempts] failed attempts.
  static Duration backoff(int attempts) {
    final factor = math.pow(2, math.min(attempts - 1, 20)).toInt();
    final wait = firstBackoff * factor;
    return wait > maxBackoff ? maxBackoff : wait;
  }

  /// Wakes the queue when the first waiting write of [account] may go again.
  void _schedule(String account) {
    _timer?.cancel();
    _timer = null;
    if (_disposed) return;
    final first = _pending?.where((w) => w.accountId == account).firstOrNull;
    final at = first?.nextAttemptAt;
    if (at == null) return;
    final wait = at.difference(_now());
    _timer = Timer(
      wait.isNegative ? Duration.zero : wait,
      () => unawaited(flush()),
    );
  }

  /// Forgets the waiting and rejected writes of every other account; with null, of every account.
  Future<void> retainOnly(String? accountId) async {
    (await _loadPending()).removeWhere((w) => w.accountId != accountId);
    (await _loadRejected()).removeWhere((w) => w.accountId != accountId);
    await _save();
  }

  void dispose() {
    _disposed = true;
    _timer?.cancel();
  }

  /// Read from the store once; from then on the lists in memory are the truth and every change is saved.
  Future<List<PendingWrite>> _loadPending() => _pendingLoad ??= _store
      .read(pendingKey)
      .then((raw) => _pending = _decode(raw, PendingWrite.fromJson));

  Future<List<RejectedWrite>> _loadRejected() => _rejectedLoad ??= _store
      .read(rejectedKey)
      .then((raw) => _rejected = _decode(raw, RejectedWrite.fromJson));

  /// Writes the lists as they are when the write runs. Writes run one after another, so the last one wins. A list
  /// never loaded is left alone in the store.
  Future<void> _save() => _saving = _saving.then((_) async {
    if (_pending case final pending?) {
      await _store.write(pendingKey, [for (final w in pending) w.toJson()]);
    }
    if (_rejected case final rejected?) {
      await _store.write(rejectedKey, [for (final w in rejected) w.toJson()]);
    }
  });

  String _newId() => List.generate(
    16,
    (_) => _random.nextInt(256).toRadixString(16).padLeft(2, '0'),
  ).join();
}

List<T> _decode<T>(Object? raw, T Function(Map<String, dynamic>) fromJson) {
  if (raw is! List) return [];
  final out = <T>[];
  for (final item in raw) {
    try {
      out.add(fromJson(item as Map<String, dynamic>));
    } on Object {
      // A damaged entry is dropped rather than blocking the rest.
    }
  }
  return out;
}
