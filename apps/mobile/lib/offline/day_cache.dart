/// The last fetched day of each screen, kept so the app can show it with its timestamp when the server can't be
/// reached. Only the server computes scores; offline, the app shows what it last received and when.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../storage/json_store.dart';

final dayCacheProvider = Provider<DayCache>(
  (ref) => DayCache(ref.watch(jsonStoreProvider), ref.watch(clockProvider)),
);

/// A screen whose day is cached, one day each: the last one fetched.
enum CachedView {
  /// Today (`GET /days/{date}`). Its file is the one the cache used before it kept a day per screen.
  today('last_day'),

  /// Train: the train day and the routines.
  train('last_day.train');

  const CachedView(this.storeKey);

  /// The [JsonStore] key the view's day is kept under.
  final String storeKey;
}

/// A day's data, fresh from the server or from the cache.
class CachedDay {
  const CachedDay({
    required this.day,
    required this.data,
    required this.fetchedAt,
    required this.fromCache,
  });

  /// The local date, `YYYY-MM-DD`. Offline, it can be an earlier day than the one asked for.
  final String day;

  /// The response body, as JSON. The screen decodes it with the generated model.
  final Map<String, dynamic> data;

  /// When the server sent it.
  final DateTime fetchedAt;

  /// Whether this came from the cache because the server couldn't be reached.
  final bool fromCache;
}

/// Keeps one day per [CachedView]: the last one fetched, for the signed-in account.
class DayCache {
  DayCache(this._store, this._now);

  final JsonStore _store;
  final DateTime Function() _now;

  /// Fetches [view]'s [day] with [load] and caches it. When the server can't be reached, or answers that it is unavailable,
  /// returns the cached day instead (which may be an earlier one); with nothing cached, rethrows.
  Future<CachedDay> fetch({
    required CachedView view,
    required String accountId,
    required String day,
    required Future<Map<String, dynamic>> Function() load,
  }) async {
    try {
      final data = await load();
      final fetched = CachedDay(
        day: day,
        data: data,
        fetchedAt: _now().toUtc(),
        fromCache: false,
      );
      await _store.write(view.storeKey, {
        'account_id': accountId,
        'day': day,
        'fetched_at': fetched.fetchedAt.toIso8601String(),
        'data': data,
      });
      return fetched;
    } on NetworkException {
      final cached = await read(view, accountId);
      if (cached == null) rethrow;
      return cached;
    } on ApiException catch (e) {
      if (!e.isTransient) rethrow;
      final cached = await read(view, accountId);
      if (cached == null) rethrow;
      return cached;
    }
  }

  /// [view]'s cached day for [accountId], if any.
  Future<CachedDay?> read(CachedView view, String accountId) async {
    final raw = await _store.read(view.storeKey);
    if (raw is! Map<String, dynamic> || raw['account_id'] != accountId) {
      return null;
    }
    final fetchedAt = DateTime.tryParse('${raw['fetched_at']}');
    final data = raw['data'];
    final day = raw['day'];
    if (fetchedAt == null || data is! Map<String, dynamic> || day is! String) {
      return null;
    }
    return CachedDay(
      day: day,
      data: data,
      fetchedAt: fetchedAt,
      fromCache: true,
    );
  }

  /// Forgets every cached day unless it belongs to [accountId]; with null, forgets them all.
  Future<void> retainOnly(String? accountId) async {
    for (final view in CachedView.values) {
      final raw = await _store.read(view.storeKey);
      if (raw == null) continue;
      if (accountId != null && raw is Map && raw['account_id'] == accountId) {
        continue;
      }
      await _store.write(view.storeKey, null);
    }
  }
}
