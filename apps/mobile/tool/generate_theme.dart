/// Writes `lib/theme/tokens.g.dart` and `assets/icons/` from `design/tokens.json`.
///
/// Run from `apps/mobile`:
///
///     dart run tool/generate_theme.dart          # regenerate
///     dart run tool/generate_theme.dart --check  # exit 1 if the committed files are out of date
library;

import 'dart:convert';
import 'dart:io';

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
    generatedDartPath: utf8.encode(await _format(generateTokensDart(tokens))),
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

/// Formats [source] with the SDK's `dart format`, the same formatter the checks run.
Future<String> _format(String source) async {
  final dir = await Directory.systemTemp.createTemp('pulse_theme');
  try {
    // Inside the package, so the formatter reads its language version and page width from pubspec and
    // analysis_options; written to a temporary file so a failed run leaves the committed file alone.
    final tmp = File('${dir.path}/tokens.g.dart');
    await tmp.writeAsString(source);
    final result = await Process.run(Platform.resolvedExecutable, [
      'format',
      '--language-version=${await _languageVersion()}',
      '--page-width=${await _pageWidth()}',
      tmp.path,
    ]);
    if (result.exitCode != 0) {
      throw StateError('dart format failed: ${result.stderr}');
    }
    return await tmp.readAsString();
  } finally {
    await dir.delete(recursive: true);
  }
}

Future<String> _languageVersion() async {
  final pubspec = await File('pubspec.yaml').readAsString();
  final match = RegExp(r'''sdk:\s*['"]?\^?(\d+\.\d+)''').firstMatch(pubspec);
  if (match == null) throw StateError('no SDK constraint in pubspec.yaml');
  return match[1]!;
}

Future<int> _pageWidth() async {
  final options = File('analysis_options.yaml');
  if (!options.existsSync()) return 80;
  final match = RegExp(r'page_width:\s*(\d+)')
      .firstMatch(await options.readAsString());
  return match == null ? 80 : int.parse(match[1]!);
}
