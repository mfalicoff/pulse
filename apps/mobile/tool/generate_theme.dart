/// Writes `lib/theme/tokens.g.dart` and `assets/icons/` from `design/tokens.json`.
///
/// Run from `apps/mobile`:
///
///     dart run tool/generate_theme.dart          # regenerate
///     dart run tool/generate_theme.dart --check  # exit 1 if the committed files are out of date
library;

import 'dart:convert';
import 'dart:io';

import 'dart_format.dart';
import 'theme_generator.dart';

Future<void> main(List<String> args) async {
  final check = args.contains('--check');
  final tokensFile = File(tokensPath);
  if (!tokensFile.existsSync()) {
    stderr.writeln('Run this from apps/mobile: $tokensPath not found');
    exit(2);
  }
  final tokens =
      jsonDecode(await tokensFile.readAsString()) as Map<String, dynamic>;

  final expected = <String, List<int>>{
    generatedDartPath: utf8.encode(
      await formatDart(generateTokensDart(tokens), 'tokens.g.dart'),
    ),
    for (final MapEntry(key: asset, value: source) in iconFiles(tokens).entries)
      asset: await File('../../design/$source').readAsBytes(),
  };

  final stale = <String>[];
  for (final MapEntry(key: path, value: bytes) in expected.entries) {
    final file = File(path);
    if (file.existsSync() && _same(await file.readAsBytes(), bytes)) continue;
    stale.add(path);
    if (!check) {
      await file.parent.create(recursive: true);
      await file.writeAsBytes(bytes);
    }
  }
  final iconDir = Directory(iconsAssetDir);
  if (iconDir.existsSync()) {
    for (final entity in iconDir.listSync().whereType<File>()) {
      final path = '$iconsAssetDir/${entity.uri.pathSegments.last}';
      if (expected.containsKey(path)) continue;
      stale.add(path);
      if (!check) await entity.delete();
    }
  }

  if (stale.isEmpty) {
    stdout.writeln('Theme is up to date with design/tokens.json.');
  } else if (check) {
    stderr
      ..writeln('Out of date with design/tokens.json:')
      ..writeAll(stale.map((p) => '  $p\n'))
      ..writeln(
        'Run `dart run tool/generate_theme.dart` from apps/mobile and commit the result.',
      );
    exit(1);
  } else {
    stdout
      ..writeln('Wrote:')
      ..writeAll(stale.map((p) => '  $p\n'));
  }
}

bool _same(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}
