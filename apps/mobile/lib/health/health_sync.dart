/// Uploads the phone's health store to `pulse-api`: new, changed and deleted records of every type the user allowed,
/// read page by page from where the last upload stopped (`POST /health/samples`).
///
/// Shared by Android and iOS: the platform part is only the reader in `packages/pulse_health`. It runs when the app
/// opens or comes back, and in the background task (`background_sync.dart`), in whichever isolate gets there first.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io' show Platform;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:pulse_health/pulse_health.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../notifications/routine_prompts.dart';
import '../storage/isolate_lock.dart';
import '../storage/json_store.dart';

/// The phone's health store.
final healthStoreProvider = Provider<PulseHealth>((ref) => const PulseHealth());

/// Which store this phone's samples come from.
final healthSourceProvider = Provider<HealthSource>(
  (ref) => Platform.isIOS ? HealthSource.healthkit : HealthSource.healthConnect,
);

/// Held while an upload runs, so the app and the background task never upload at the same time.
final healthSyncLockProvider = Provider<IsolateLock>(
  (ref) => NamedIsolateLock('pulse.health_sync'),
);

final healthSyncProvider = Provider<HealthSync>((ref) {
  final auth = ref.read(authProvider.notifier);
  return HealthSync(
    store: ref.watch(jsonStoreProvider),
    health: ref.watch(healthStoreProvider),
    api: ref.watch(apiProvider),
    source: ref.watch(healthSourceProvider),
    lock: ref.watch(healthSyncLockProvider),
    now: ref.watch(clockProvider),
    accountId: () async => (await auth.current()).account?.id,
    onSent: ref.watch(routinePromptsProvider).noteUploaded,
  );
});

/// How an upload ended.
enum HealthSyncOutcome {
  /// Everything readable is on the server.
  done,

  /// Nothing to do: signed out, no health store, or nothing allowed.
  idle,

  /// Another upload is running, in this isolate or another.
  busy,

  /// Stopped early (offline, the server unavailable, or out of time). What was sent is kept; the rest goes next time.
  retryLater,
}

class HealthSync {
  HealthSync({
    required this._store,
    required this._health,
    required this._api,
    required this._source,
    required this._lock,
    required this._now,
    required this._accountId,
    this._onSent,
  });

  /// The [JsonStore] key: the signed-in account and, per type, the anchor the next read starts from. Anchors only;
  /// no health values are kept on the phone.
  static const stateKey = 'health_sync';

  /// How far back the first upload reads. Health Connect lets an app read 30 days before it was first allowed.
  static const firstReadWindow = Duration(days: 30);

  /// The contract's limits for one batch: 1000 samples, 1000 deletions, 2 MB. The size limit keeps a margin.
  static const maxSamples = 1000;
  static const maxDeletions = 1000;
  static const maxBytes = 1500000;

  /// A background task has about ten minutes; the upload stops starting pages after this.
  static const maxRunTime = Duration(minutes: 8);

  final JsonStore _store;
  final PulseHealth _health;
  final PulseApi _api;
  final HealthSource _source;
  final IsolateLock _lock;
  final DateTime Function() _now;
  final Future<String?> Function() _accountId;

  /// Told about each page once it is on the server: the "which routine?" prompt looks for new workouts in it.
  final Future<void> Function(HealthSource, List<Map<String, dynamic>>)?
  _onSent;

  Future<HealthSyncOutcome>? _running;

  /// Uploads what changed since the last upload. Concurrent calls in this isolate share one run; a run in another
  /// isolate makes this one return [HealthSyncOutcome.busy].
  Future<HealthSyncOutcome> run() => _running ??= _lock
      .tryRun(_run)
      .then((outcome) => outcome ?? HealthSyncOutcome.busy)
      .whenComplete(() => _running = null);

  /// Forgets where the uploads stopped, so the next account starts afresh.
  Future<void> forget() => _store.write(stateKey, null);

  Future<HealthSyncOutcome> _run() async {
    final account = await _accountId();
    if (account == null) return HealthSyncOutcome.idle;
    if (await _health.status() != HealthStoreStatus.available) {
      return HealthSyncOutcome.idle;
    }
    final Set<HealthDataType> granted;
    try {
      granted = await _health.grantedTypes();
    } on HealthStoreException {
      return HealthSyncOutcome.retryLater;
    }
    if (granted.isEmpty) return HealthSyncOutcome.idle;

    final state = await _loadState(account);
    final started = _now();
    for (final type in HealthDataType.values) {
      if (!granted.contains(type)) continue;
      var expiredOnce = false;
      while (true) {
        if (_now().difference(started) > maxRunTime) {
          return HealthSyncOutcome.retryLater;
        }
        final HealthPage page;
        try {
          page = await _health.read(
            type,
            anchor: state.anchors[type.wireName],
            since: _now().subtract(firstReadWindow),
          );
        } on HealthStoreException catch (e) {
          if (e.code == HealthStoreException.anchorExpired && !expiredOnce) {
            // Read the window again; the server ignores what it already has. Deletions in the gap are missed.
            expiredOnce = true;
            state.anchors.remove(type.wireName);
            continue;
          }
          if (e.code == HealthStoreException.permissionDenied) break;
          return HealthSyncOutcome.retryLater;
        }
        final sent = await _upload(page);
        if (sent != null) return sent;
        // The page is on the server; the next read starts after it. Saved only for the account it was read for.
        if (await _accountId() != account) return HealthSyncOutcome.idle;
        state.anchors[type.wireName] = page.anchor;
        await _store.write(stateKey, state.toJson());
        // Only once the anchor is saved: a page whose upload failed is read again, deletions included.
        await _health.anchorSaved(page.anchor);
        await _onSent?.call(_source, page.samples);
        if (!page.hasMore) break;
      }
    }
    return HealthSyncOutcome.done;
  }

  /// Sends [page] in batches within the contract's limits. Returns null when it is all on the server, or how the
  /// run ends when it can't be sent now.
  Future<HealthSyncOutcome?> _upload(HealthPage page) async {
    for (final batch in batches(_source, page)) {
      try {
        await _api.uploadHealthSamples(batch);
      } on NetworkException {
        return HealthSyncOutcome.retryLater;
      } on NotSignedInException {
        return HealthSyncOutcome.idle;
      } on SessionExpiredException {
        return HealthSyncOutcome.idle;
      } on ApiException catch (e) {
        if (e.statusCode == 400) {
          // The server refused the envelope. Sending it again would fail the same way and hold back every later
          // record of this type, so the batch is skipped.
          continue;
        }
        return HealthSyncOutcome.retryLater;
      }
    }
    return null;
  }

  /// Splits [page] into batches within the contract's limits. Samples the generated client can't parse are left
  /// out; the server checks the rest and lists any it refuses.
  static List<HealthSampleBatch> batches(HealthSource source, HealthPage page) {
    final out = <HealthSampleBatch>[];
    var samples = <HealthSample>[];
    var bytes = 0;
    void flush({List<String>? deleted}) {
      if (samples.isEmpty && (deleted == null || deleted.isEmpty)) return;
      out.add(
        HealthSampleBatch(
          source: source,
          samples: samples,
          deletedRecordIds: deleted == null || deleted.isEmpty ? null : deleted,
        ),
      );
      samples = [];
      bytes = 0;
    }

    for (final json in page.samples) {
      final HealthSample sample;
      try {
        sample = HealthSample.fromJson(json);
      } on Object {
        continue;
      }
      final size = utf8.encode(jsonEncode(json)).length + 1;
      if (samples.length >= maxSamples || bytes + size > maxBytes) flush();
      samples.add(sample);
      bytes += size;
    }
    // Deletions go last, so a record edited and then deleted in the same page ends deleted.
    final deleted = page.deletedRecordIds
        .where((id) => id.isNotEmpty && id.length <= 256)
        .toList();
    if (deleted.isEmpty) {
      flush();
      return out;
    }
    for (var i = 0; i < deleted.length; i += maxDeletions) {
      final end = i + maxDeletions < deleted.length
          ? i + maxDeletions
          : deleted.length;
      // Deleted ids are short: one batch's worth fits beside the last samples only when those are small.
      if (bytes + (end - i) * 260 > maxBytes) flush();
      flush(deleted: deleted.sublist(i, end));
    }
    return out;
  }

  Future<_State> _loadState(String account) async {
    final raw = await _store.read(stateKey);
    if (raw is Map<String, dynamic> &&
        raw['account_id'] == account &&
        raw['source'] == _source.value &&
        raw['anchors'] is Map<String, dynamic>) {
      return _State(account, _source, {
        for (final MapEntry(:key, :value)
            in (raw['anchors'] as Map<String, dynamic>).entries)
          if (value is String) key: value,
      });
    }
    // Another account's anchors (or none): this account starts from the first-read window.
    return _State(account, _source, {});
  }
}

class _State {
  _State(this.accountId, this.source, this.anchors);

  final String accountId;
  final HealthSource source;

  /// Per [HealthDataType.wireName].
  final Map<String, String> anchors;

  Map<String, dynamic> toJson() => {
    'account_id': accountId,
    'source': source.value,
    'anchors': anchors,
  };
}
