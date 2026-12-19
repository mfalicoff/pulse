/// Where this device's tokens live between launches: the Keychain on iOS, the Keystore-backed encrypted storage on
/// Android. Never plain preferences, files or logs.
library;

import 'dart:convert';

import 'package:flutter_secure_storage/flutter_secure_storage.dart';

import '../api/api_client.dart';

/// A signed-in device: the server it signed in to and the tokens the server gave it.
class StoredSession {
  const StoredSession({required this.server, required this.session});

  factory StoredSession.fromJson(Map<String, dynamic> json) => StoredSession(
    server: Uri.parse(json['server'] as String),
    session: Session.fromJson(json['session'] as Map<String, dynamic>),
  );

  /// The server's address, as normalised by `parseServerAddress`.
  final Uri server;
  final Session session;

  Map<String, dynamic> toJson() => {
    'server': server.toString(),
    'session': session.toJson(),
  };
}

/// Keeps the [StoredSession] of this device.
abstract interface class SessionStore {
  Future<StoredSession?> read();

  /// Replaces the stored session; null deletes it.
  Future<void> write(StoredSession? session);
}

/// The platform's secure storage: the Keychain on iOS (readable after the first unlock, so a background upload
/// can refresh tokens, and never synced to other devices), and on Android values encrypted with a Keystore key.
class SecureSessionStore implements SessionStore {
  SecureSessionStore([FlutterSecureStorage? storage])
    : _storage =
          storage ??
          const FlutterSecureStorage(
            iOptions: IOSOptions(
              accessibility: KeychainAccessibility.first_unlock_this_device,
            ),
          );

  static const _key = 'pulse.session';

  final FlutterSecureStorage _storage;

  @override
  Future<StoredSession?> read() async {
    final raw = await _storage.read(key: _key);
    if (raw == null) return null;
    try {
      return StoredSession.fromJson(jsonDecode(raw) as Map<String, dynamic>);
    } on Object {
      // Written by an older, incompatible version, or damaged: the user signs in again.
      await _storage.delete(key: _key);
      return null;
    }
  }

  @override
  Future<void> write(StoredSession? session) async {
    if (session == null) {
      await _storage.delete(key: _key);
    } else {
      await _storage.write(key: _key, value: jsonEncode(session.toJson()));
    }
  }
}

/// Keeps the session in memory, for tests.
class MemorySessionStore implements SessionStore {
  MemorySessionStore([this.session]);

  StoredSession? session;

  /// How many times the session was written, for tests of token rotation.
  int writes = 0;

  @override
  Future<StoredSession?> read() async => session;

  @override
  Future<void> write(StoredSession? session) async {
    writes++;
    this.session = session;
  }
}
