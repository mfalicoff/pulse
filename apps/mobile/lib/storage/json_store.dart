/// Small JSON documents the app keeps between launches: the server address, the last fetched day and the write
/// queue. Not for tokens, which live in the Keychain or Keystore (`lib/auth/session_store.dart`).
library;

import 'dart:convert';
import 'dart:io';

/// A key-value store of JSON values.
abstract interface class JsonStore {
  Future<Object?> read(String key);

  /// Replaces the value of [key]. A null [value] deletes it.
  Future<void> write(String key, Object? value);
}

/// One file per key in the app's private support directory. Writes go to a temporary file first and are renamed
/// over the old one, so a crash mid-write leaves the previous value.
class FileJsonStore implements JsonStore {
  /// [directory] is resolved on first use, so creating the store needs no platform call.
  FileJsonStore(Future<Directory> Function() directory)
    : _directory = directory;

  final Future<Directory> Function() _directory;
  late final Future<Directory> _resolved = _directory();

  Future<File> _file(String key) async {
    if (!RegExp(r'^[a-z0-9_.-]+$').hasMatch(key)) {
      throw ArgumentError.value(key, 'key', 'must be a plain file name');
    }
    return File('${(await _resolved).path}/$key.json');
  }

  @override
  Future<Object?> read(String key) async {
    final file = await _file(key);
    if (!await file.exists()) return null;
    try {
      return jsonDecode(await file.readAsString());
    } on FormatException {
      // A damaged file is treated as empty; the next write replaces it.
      return null;
    }
  }

  @override
  Future<void> write(String key, Object? value) async {
    final file = await _file(key);
    if (value == null) {
      if (await file.exists()) await file.delete();
      return;
    }
    await file.parent.create(recursive: true);
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(jsonEncode(value), flush: true);
    await tmp.rename(file.path);
  }
}

/// Keeps values in memory, for tests.
class MemoryJsonStore implements JsonStore {
  final values = <String, Object?>{};

  @override
  Future<Object?> read(String key) async =>
      values.containsKey(key) ? jsonDecode(jsonEncode(values[key])) : null;

  @override
  Future<void> write(String key, Object? value) async {
    if (value == null) {
      values.remove(key);
    } else {
      values[key] = jsonDecode(jsonEncode(value));
    }
  }
}
