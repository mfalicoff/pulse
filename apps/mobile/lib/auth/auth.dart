/// Signing in to a Pulse server and staying signed in: the server address, sign-in and sign-up, the tokens in the
/// Keychain or Keystore, and renewing the access token with the device's refresh token without the user noticing.
///
/// The rules are in `docs/pulse/architecture.md`, "Multi-user": a 15-minute access token, and a 60-day refresh token
/// per device that rotates on every use (a reused one revokes the device).
library;

import 'dart:async';
import 'dart:io' show Platform;

import 'package:device_info_plus/device_info_plus.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:http/http.dart' as http;
import 'package:path_provider/path_provider.dart';

import '../api/api_client.dart';
import '../health/health_sync.dart';
import '../notifications/routine_prompts.dart';
import '../offline/day_cache.dart';
import '../offline/write_queue.dart';
import '../storage/isolate_lock.dart';
import '../storage/json_store.dart';
import 'server_address.dart';
import 'session_store.dart';

export 'server_address.dart';
export 'session_store.dart';

/// The HTTP client every request goes through.
final httpClientProvider = Provider<http.Client>((ref) {
  final client = http.Client();
  ref.onDispose(client.close);
  return client;
});

/// The app's small JSON documents, in its private support directory.
final jsonStoreProvider = Provider<JsonStore>(
  (ref) => FileJsonStore(getApplicationSupportDirectory),
);

/// Where the tokens live: the Keychain or Keystore.
final sessionStoreProvider = Provider<SessionStore>(
  (ref) => SecureSessionStore(),
);

/// Held while the tokens are renewed, by whichever isolate renews them: the app's or the background upload's. A
/// refresh token works once, so two isolates renewing with the same one would revoke the device.
final sessionLockProvider = Provider<IsolateLock>(
  (ref) => NamedIsolateLock('pulse.session'),
);

/// The current time. Tests replace it.
final clockProvider = Provider<DateTime Function()>((ref) => DateTime.now);

/// How this device is listed under the account's devices: the phone's model, such as "Pixel 9" or "iPhone 16", so
/// someone with two phones can tell them apart. Falls back to a generic name when the model can't be read.
final deviceNameProvider = FutureProvider<String>((ref) async {
  try {
    final info = DeviceInfoPlugin();
    if (Platform.isIOS) {
      final ios = await info.iosInfo;
      return deviceNameFrom(model: ios.modelName, fallback: 'iPhone');
    }
    if (Platform.isAndroid) {
      final android = await info.androidInfo;
      return deviceNameFrom(
        brand: android.manufacturer,
        model: android.model,
        fallback: 'Android phone',
      );
    }
  } on Object {
    // A model that can't be read isn't worth failing sign-in for.
  }
  if (Platform.isIOS) return 'iPhone';
  if (Platform.isAndroid) return 'Android phone';
  return 'Pulse app';
});

/// The device name the server stores: "[brand] [model]", without repeating a brand the model already starts with,
/// trimmed to the contract's 100 characters, or [fallback] when there is no model.
String deviceNameFrom({
  String? brand,
  required String model,
  required String fallback,
}) {
  final m = model.trim();
  if (m.isEmpty) return fallback;
  var b = brand?.trim() ?? '';
  if (b.isNotEmpty) b = b[0].toUpperCase() + b.substring(1);
  final name = b.isEmpty || m.toLowerCase().startsWith(b.toLowerCase())
      ? m
      : '$b $m';
  return name.length <= 100 ? name : name.substring(0, 100).trimRight();
}

/// Whether this app is signed in, and to which server.
final authProvider = AsyncNotifierProvider<AuthController, AuthState>(
  AuthController.new,
);

/// Sends requests to the signed-in server, adding the access token and renewing it as needed.
final apiTransportProvider = Provider<ApiTransport>(
  (ref) => AuthenticatedTransport(
    ref.read(authProvider.notifier),
    ref.watch(httpClientProvider),
  ),
);

/// The generated client for `pulse-api`, on [apiTransportProvider].
final apiProvider = Provider<PulseApi>(
  (ref) => PulseApi(ref.watch(apiTransportProvider)),
);

/// Not signed in: there are no tokens on this device.
class NotSignedInException implements Exception {
  const NotSignedInException();

  @override
  String toString() => 'NotSignedInException';
}

/// The server refused this device's refresh token (expired, reused, or the device was revoked), so the app signed
/// out. The user signs in again.
class SessionExpiredException implements Exception {
  const SessionExpiredException();

  @override
  String toString() => 'SessionExpiredException';
}

/// The address answered, but not as a Pulse server.
class NotPulseServerException implements Exception {
  const NotPulseServerException();

  @override
  String toString() => 'NotPulseServerException';
}

/// The app's sign-in state.
class AuthState {
  const AuthState({this.server, this.session, this.sessionExpired = false});

  /// The server the app talks to: the signed-in one, or the last one chosen.
  final Uri? server;

  /// This device's tokens, when signed in.
  final StoredSession? session;

  /// The app signed out because the server refused the refresh token, so sign-in can say why.
  final bool sessionExpired;

  bool get signedIn => session != null;

  /// The signed-in account, when signed in.
  Account? get account => session?.session.account;
}

class AuthController extends AsyncNotifier<AuthState> {
  /// The key of the last chosen server address in the [JsonStore].
  static const serverKey = 'server';

  /// How long before the access token expires the app renews it, so a request doesn't leave with a token that
  /// expires on the way.
  static const renewBefore = Duration(seconds: 60);

  Future<StoredSession>? _refreshing;

  @override
  Future<AuthState> build() async {
    final stored = await ref.read(sessionStoreProvider).read();
    if (stored != null) {
      return AuthState(server: stored.server, session: stored);
    }
    final saved = await ref.read(jsonStoreProvider).read(serverKey);
    Uri? server;
    if (saved is String) {
      try {
        server = parseServerAddress(saved);
      } on ServerAddressException {
        server = null;
      }
    }
    return AuthState(server: server);
  }

  /// The state once it has loaded.
  Future<AuthState> current() => future;

  DateTime _now() => ref.read(clockProvider)();

  PulseApi _api(Uri server) =>
      PulseApi(HttpApiTransport(ref.read(httpClientProvider), server));

  /// Checks that [address] is a Pulse server, without choosing it: the server screen looks the address up while it
  /// is typed. Returns the normalised address and the server's status.
  ///
  /// Throws [ServerAddressException] for an address that can't be one, [NetworkException] when nothing answers,
  /// and [NotPulseServerException] when something else answers.
  Future<(Uri, ServerStatus)> checkServer(String address) async {
    final server = parseServerAddress(address);
    try {
      return (server, await _api(server).getServerStatus());
    } on FormatException {
      throw const NotPulseServerException();
    } on ApiException catch (e) {
      if (e.isTransient) rethrow;
      throw const NotPulseServerException();
    }
  }

  /// Checks that [address] is a Pulse server and makes it the server to sign in to. Returns whether the server waits
  /// for its first account, which signs up without an invite.
  ///
  /// Throws like [checkServer].
  Future<ServerStatus> chooseServer(String address) async {
    final current = await future;
    if (current.signedIn) {
      throw StateError('Sign out before choosing another server');
    }
    final (server, status) = await checkServer(address);
    await ref.read(jsonStoreProvider).write(serverKey, server.toString());
    state = AsyncData(AuthState(server: server));
    return status;
  }

  /// Signs in to the chosen server as a new device. Throws [ApiException] (`invalid_credentials`,
  /// `invalid_request`) or [NetworkException].
  Future<void> signIn({required String email, required String password}) async {
    final server = await _chosenServer();
    final session = await _api(server).signIn(
      SignInRequest(
        email: email.trim(),
        password: password,
        deviceName: await ref.read(deviceNameProvider.future),
      ),
    );
    await _signedIn(server, session);
  }

  /// Creates an account on the chosen server and signs in as a new device. [inviteCode] is needed unless the server
  /// waits for its first account; [name] is optional. Throws [ApiException] (`invalid_invite`, `email_taken`,
  /// `invalid_request`) or [NetworkException].
  Future<void> register({
    required String email,
    required String password,
    String? name,
    String? inviteCode,
  }) async {
    final server = await _chosenServer();
    final code = inviteCode?.trim();
    final trimmedName = name?.trim();
    final session = await _api(server).register(
      RegisterRequest(
        email: email.trim(),
        password: password,
        deviceName: await ref.read(deviceNameProvider.future),
        inviteCode: code == null || code.isEmpty ? null : code,
        name: trimmedName == null || trimmedName.isEmpty ? null : trimmedName,
      ),
    );
    await _signedIn(server, session);
  }

  /// Changes the signed-in account's email and name (a blank name removes it). Throws [ApiException] (`email_taken`,
  /// `invalid_request`) or [NetworkException].
  Future<void> updateProfile({required String email, String? name}) async {
    final trimmedName = name?.trim();
    final account = await ref
        .read(apiProvider)
        .updateMe(
          AccountUpdate(
            email: email.trim(),
            name: trimmedName == null || trimmedName.isEmpty
                ? null
                : trimmedName,
          ),
        );
    await _storeAccount(account);
  }

  /// Changes the signed-in account's password. Every device stays signed in. Throws [ApiException]
  /// (`invalid_credentials` for a wrong current password, `invalid_request`, `too_many_attempts`) or
  /// [NetworkException].
  Future<void> changePassword({
    required String current,
    required String next,
  }) async {
    final api = ref.read(apiProvider);
    await api.changePassword(
      PasswordChange(currentPassword: current, newPassword: next),
    );
    try {
      // When it changed: the account page says so.
      await _storeAccount(await api.getMe());
    } on Object {
      // Changed either way; the date shows after the next refresh.
    }
  }

  /// Keeps [account] in the stored session, so the app shows it at once and after a restart. The refresh lock is
  /// held: the background upload may be renewing the tokens, and the stored tokens are the truth.
  Future<void> _storeAccount(Account account) =>
      ref.read(sessionLockProvider).run(() async {
        final store = ref.read(sessionStoreProvider);
        final latest = await store.read();
        // Signed out meanwhile, or someone else signed in: nothing to keep.
        if (latest == null || latest.session.account.id != account.id) return;
        final s = latest.session;
        final next = StoredSession(
          server: latest.server,
          session: Session(
            tokenType: s.tokenType,
            accessToken: s.accessToken,
            accessExpiresAt: s.accessExpiresAt,
            refreshToken: s.refreshToken,
            refreshExpiresAt: s.refreshExpiresAt,
            deviceId: s.deviceId,
            account: account,
          ),
        );
        await store.write(next);
        state = AsyncData(AuthState(server: next.server, session: next));
      });

  /// Signs this device out: the server forgets its tokens when it can be reached, and the phone forgets them
  /// either way.
  Future<void> signOut() async {
    final current = await future;
    final stored = current.session;
    if (stored == null) return;
    final queue = ref.read(writeQueueProvider);
    try {
      // Last chance for writes made offline; whatever is still waiting is dropped with the session.
      await queue
          .flush(ignoreBackoff: true)
          .timeout(const Duration(seconds: 10));
    } on Object {
      // Sent or not, signing out goes ahead.
    }
    try {
      await ref
          .read(apiProvider)
          .revokeDevice(stored.session.deviceId)
          .timeout(const Duration(seconds: 5));
    } on Object {
      // Offline, or already revoked: the tokens are deleted below regardless, and expire on the server.
    }
    _refreshing = null;
    await ref.read(sessionStoreProvider).write(null);
    // Another person may sign in on this phone next: forget this account's day and writes.
    await ref.read(dayCacheProvider).retainOnly(null);
    await queue.retainOnly(null);
    await ref.read(healthSyncProvider).forget();
    await ref.read(routinePromptsProvider).forget();
    state = AsyncData(AuthState(server: stored.server));
  }

  /// A valid access token, renewed first when it expires within [renewBefore]. Throws [NotSignedInException],
  /// [SessionExpiredException] or, when renewal can't reach the server, [NetworkException].
  Future<String> accessToken() async {
    final stored = (await future).session;
    if (stored == null) throw const NotSignedInException();
    final expires = stored.session.accessExpiresAt;
    if (expires.isAfter(_now().add(renewBefore))) {
      return stored.session.accessToken;
    }
    return (await _refresh()).session.accessToken;
  }

  /// The server refused [rejected]. Returns a newer token: the current one if another request renewed it already,
  /// otherwise a renewed one. Throws like [accessToken].
  Future<String> renewAfterRejected(String rejected) async {
    final stored = (await future).session;
    if (stored == null) throw const NotSignedInException();
    if (stored.session.accessToken != rejected) {
      return stored.session.accessToken;
    }
    return (await _refresh()).session.accessToken;
  }

  /// Signs out because the server no longer accepts this device. Keeps the server, and says why.
  Future<void> expire() async {
    final current = await future;
    if (!current.signedIn) return;
    _refreshing = null;
    await ref.read(sessionStoreProvider).write(null);
    state = AsyncData(AuthState(server: current.server, sessionExpired: true));
  }

  /// Renews the tokens. Concurrent callers share one request, because the refresh token works only once: a second
  /// request with the same token would revoke the device.
  Future<StoredSession> _refresh() =>
      _refreshing ??= _doRefresh().whenComplete(() => _refreshing = null);

  Future<StoredSession> _doRefresh() =>
      ref.read(sessionLockProvider).run(_refreshHoldingLock);

  Future<StoredSession> _refreshHoldingLock() async {
    var stored = (await future).session;
    if (stored == null) throw const NotSignedInException();
    // The background upload runs in another isolate and may have renewed the tokens, or signed out, since this one
    // read them. The stored tokens are the truth.
    final latest = await ref.read(sessionStoreProvider).read();
    if (latest == null) {
      await expire();
      throw const SessionExpiredException();
    }
    if (latest.session.refreshToken != stored.session.refreshToken) {
      stored = latest;
      state = AsyncData(AuthState(server: latest.server, session: latest));
      if (latest.session.accessExpiresAt.isAfter(_now().add(renewBefore))) {
        return latest;
      }
    }
    if (!stored.session.refreshExpiresAt.isAfter(_now())) {
      await expire();
      throw const SessionExpiredException();
    }
    final Session renewed;
    try {
      renewed = await _api(stored.server).refreshSession(
        RefreshRequest(refreshToken: stored.session.refreshToken),
      );
    } on ApiException catch (e) {
      if (e.isTransient) rethrow;
      await expire();
      throw const SessionExpiredException();
    }
    final next = StoredSession(server: stored.server, session: renewed);
    // Stored before anything else: the old refresh token is used up now.
    await ref.read(sessionStoreProvider).write(next);
    state = AsyncData(AuthState(server: stored.server, session: next));
    return next;
  }

  Future<Uri> _chosenServer() async {
    final current = await future;
    if (current.signedIn) throw StateError('Already signed in');
    final server = current.server;
    if (server == null) throw StateError('Choose a server first');
    return server;
  }

  Future<void> _signedIn(Uri server, Session session) async {
    final stored = StoredSession(server: server, session: session);
    await ref.read(sessionStoreProvider).write(stored);
    // After an expired session the offline data stays for the same account, and goes for anyone else.
    final accountId = session.account.id;
    await ref.read(dayCacheProvider).retainOnly(accountId);
    await ref.read(writeQueueProvider).retainOnly(accountId);
    state = AsyncData(AuthState(server: server, session: stored));
    unawaited(ref.read(writeQueueProvider).flush(ignoreBackoff: true));
  }
}

/// The transport the app's [PulseApi] uses: it sends authenticated requests with the access token, renews the
/// token before it expires, and on a `401` renews it once and retries. A second `401` means the server no longer
/// accepts this device, and the app signs out.
class AuthenticatedTransport implements ApiTransport {
  AuthenticatedTransport(this._auth, this._client);

  final AuthController _auth;
  final http.Client _client;

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    final state = await _auth.current();
    final server = state.server;
    if (server == null) throw const NotSignedInException();
    final http = HttpApiTransport(_client, server);
    if (!request.authenticated) return http.send(request);

    final token = await _auth.accessToken();
    final response = await http.send(request, accessToken: token);
    if (response.statusCode != 401) return response;

    final renewed = await _auth.renewAfterRejected(token);
    final retried = await http.send(request, accessToken: renewed);
    if (retried.statusCode == 401) await _auth.expire();
    return retried;
  }
}
