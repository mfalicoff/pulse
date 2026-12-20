import 'dart:convert';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/storage/json_store.dart';

/// An invented `pulse-api` that follows the contract's auth rules: 15-minute access tokens, refresh tokens that work
/// once, and a reused refresh token revoking its device. Every user and value is made up.
class FakePulseServer {
  FakePulseServer({required this.now});

  DateTime Function() now;

  /// Accounts by email: (id, password).
  final accounts = <String, (String, String)>{
    'runner@example.com': ('acct-1', 'correct horse'),
    'swimmer@example.com': ('acct-2', 'battery staple'),
  };

  /// Names by account id; an account without one has none.
  final names = <String, String>{};

  /// When each account's password last changed, by account id.
  final passwordChanged = <String, DateTime>{};

  bool setupRequired = false;
  final validInvites = <String>{'ABCD-EFGH-JKMN-PQRS'};

  /// When set, every request fails as if the network were down.
  bool offline = false;

  /// When set, every request fails its TLS handshake, as a server with a certificate the phone doesn't trust would.
  bool untrustedCertificate = false;

  /// When set, every request answers 200 with a web page, as a server that isn't Pulse would.
  bool notPulse = false;

  /// When set, every request answers 503 from a proxy, with an HTML body.
  bool unavailable = false;

  final requests = <http.Request>[];

  /// device id → (account id, access token, refresh token, revoked).
  final _devices = <String, _Device>{};
  final _usedRefreshTokens = <String, String>{};
  var _counter = 0;

  /// Extra routes for tests: return a response to handle the request, or null to fall through.
  http.Response? Function(http.Request request, String? accountId)? route;

  int get refreshCalls =>
      requests.where((r) => r.url.path.endsWith('/auth/refresh')).length;

  /// Expires every access token now, as if 15 minutes had passed on the server.
  void expireAccessTokens() {
    for (final d in _devices.values) {
      d.accessExpires = now().subtract(const Duration(seconds: 1));
    }
  }

  void revokeAll() {
    for (final d in _devices.values) {
      d.revoked = true;
    }
  }

  late final client = MockClient((request) async {
    if (offline) throw http.ClientException('offline');
    if (untrustedCertificate) throw const HandshakeException('untrusted');
    requests.add(request);
    if (notPulse) return http.Response('<html>Welcome</html>', 200);
    if (unavailable) {
      return http.Response('<html>Bad gateway</html>', 503);
    }
    final path = request.url.path;
    final body = request.body.isEmpty
        ? const <String, dynamic>{}
        : jsonDecode(request.body) as Map<String, dynamic>;

    switch ((request.method, path)) {
      case ('GET', '/api/v1/server'):
        return _json(200, {'setup_required': setupRequired});
      case ('POST', '/api/v1/auth/sign-in'):
        final account = accounts[body['email']];
        if (account == null || account.$2 != body['password']) {
          return _error(401, 'invalid_credentials');
        }
        return _json(200, _newSession(account.$1, body['email'] as String));
      case ('POST', '/api/v1/auth/register'):
        final email = body['email'] as String;
        if (accounts.containsKey(email)) return _error(409, 'email_taken');
        if (!setupRequired && !validInvites.remove(body['invite_code'])) {
          return _error(400, 'invalid_invite');
        }
        setupRequired = false;
        final id = 'acct-${accounts.length + 1}';
        accounts[email] = (id, body['password'] as String);
        if (body['name'] case final String name) names[id] = name;
        return _json(201, _newSession(id, email));
      case ('POST', '/api/v1/auth/refresh'):
        final token = body['refresh_token'] as String;
        final reused = _usedRefreshTokens[token];
        if (reused != null) {
          _devices[reused]!.revoked = true;
          return _error(401, 'unauthorized');
        }
        final entry = _devices.entries
            .where((e) => e.value.refresh == token && !e.value.revoked)
            .firstOrNull;
        if (entry == null) return _error(401, 'unauthorized');
        _usedRefreshTokens[token] = entry.key;
        final d = entry.value;
        _issue(d);
        return _json(200, _session(entry.key, d));
    }

    final device = _authenticate(request);
    if (path.startsWith('/api/v1/devices/') && request.method == 'DELETE') {
      if (device == null) return _error(401, 'unauthorized');
      _devices[path.split('/').last]?.revoked = true;
      return http.Response('', 204);
    }
    if (route?.call(request, device?.account) case final response?) {
      if (device == null) return _error(401, 'unauthorized');
      return response;
    }
    if (path == '/api/v1/devices' && request.method == 'GET') {
      if (device == null) return _error(401, 'unauthorized');
      return _json(200, {'devices': <Object>[]});
    }
    if (path == '/api/v1/me' && request.method == 'GET') {
      if (device == null) return _error(401, 'unauthorized');
      return _json(200, _account(device.account, device.email));
    }
    if (path == '/api/v1/me' && request.method == 'PUT') {
      if (device == null) return _error(401, 'unauthorized');
      final email = (body['email'] as String).trim().toLowerCase();
      final owner = accounts[email];
      if (owner != null && owner.$1 != device.account) {
        return _error(409, 'email_taken');
      }
      final old = accounts.entries.firstWhere(
        (e) => e.value.$1 == device.account,
      );
      accounts
        ..remove(old.key)
        ..[email] = old.value;
      for (final d in _devices.values.where(
        (d) => d.account == device.account,
      )) {
        d.email = email;
      }
      if (body['name'] case final String name) {
        names[device.account] = name;
      } else {
        names.remove(device.account);
      }
      return _json(200, _account(device.account, email));
    }
    if (path == '/api/v1/me/password' && request.method == 'POST') {
      if (device == null) return _error(401, 'unauthorized');
      final (id, password) = accounts[device.email]!;
      if (body['current_password'] != password) {
        return _error(403, 'invalid_credentials');
      }
      final next = body['new_password'] as String;
      if (next.length < 8) return _error(400, 'invalid_request');
      accounts[device.email] = (id, next);
      passwordChanged[id] = now();
      return http.Response('', 204, headers: {'x-request-id': 'req-test'});
    }
    return _error(404, 'not_found');
  });

  _Device? _authenticate(http.Request request) {
    final header = request.headers['authorization'];
    if (header == null || !header.startsWith('Bearer ')) return null;
    final token = header.substring('Bearer '.length);
    return _devices.values
        .where(
          (d) =>
              d.access == token && !d.revoked && d.accessExpires.isAfter(now()),
        )
        .firstOrNull;
  }

  Map<String, dynamic> _newSession(String account, String email) {
    final id = 'dev-${++_counter}';
    final d = _Device(account, email);
    _devices[id] = d;
    _issue(d);
    return _session(id, d);
  }

  void _issue(_Device d) {
    final n = ++_counter;
    d
      ..access = 'access-$n'
      ..refresh = 'refresh-$n'
      ..accessExpires = now().add(const Duration(minutes: 15))
      ..refreshExpires = now().add(const Duration(days: 60));
  }

  Map<String, dynamic> _session(String id, _Device d) => {
    'token_type': 'Bearer',
    'access_token': d.access,
    'access_expires_at': d.accessExpires.toUtc().toIso8601String(),
    'refresh_token': d.refresh,
    'refresh_expires_at': d.refreshExpires.toUtc().toIso8601String(),
    'device_id': id,
    'account': _account(d.account, d.email),
  };

  Map<String, dynamic> _account(String id, String email) => {
    'id': id,
    'email': email,
    'name': ?names[id],
    'is_admin': id == 'acct-1',
    'created_at': '2026-01-05T08:00:00Z',
    if (passwordChanged[id] case final changed?)
      'password_changed_at': changed.toUtc().toIso8601String(),
  };
}

class _Device {
  _Device(this.account, this.email);

  final String account;
  String email;
  late String access;
  late String refresh;
  late DateTime accessExpires;
  late DateTime refreshExpires;
  bool revoked = false;
}

http.Response _json(int status, Object body) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json', 'x-request-id': 'req-test'},
);

http.Response _error(int status, String code) => _json(status, {
  'code': code,
  'message': 'Refused.',
  'request_id': 'req-test',
});

/// A test clock that only moves when told to.
class TestClock {
  DateTime value = DateTime.utc(2026, 3, 2, 6, 15);

  DateTime call() => value;

  void advance(Duration d) => value = value.add(d);
}

/// A container wired to [server], with storage in memory.
ProviderContainer testContainer({
  required FakePulseServer server,
  required TestClock clock,
  MemorySessionStore? sessions,
  MemoryJsonStore? store,
}) {
  final container = ProviderContainer(
    overrides: [
      httpClientProvider.overrideWithValue(server.client),
      sessionStoreProvider.overrideWithValue(sessions ?? MemorySessionStore()),
      jsonStoreProvider.overrideWithValue(store ?? MemoryJsonStore()),
      clockProvider.overrideWithValue(clock.call),
      deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
    ],
  );
  return container;
}
