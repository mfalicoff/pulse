import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import '../../tool/theme_generator.dart';

/// Fails when `lib/theme/tokens.g.dart` or `assets/icons/` is out of date with `design/tokens.json`.
/// Fix: `dart run tool/generate_theme.dart` from apps/mobile.
void main() {
  final tokens =
      jsonDecode(File(tokensPath).readAsStringSync()) as Map<String, dynamic>;

  test('tokens.g.dart is generated from design/tokens.json', () {
    final committed = File(generatedDartPath).readAsStringSync();
    expect(
      normalizeForComparison(committed),
      normalizeForComparison(generateTokensDart(tokens)),
      reason: 'Run `dart run tool/generate_theme.dart` from apps/mobile.',
    );
  });

  test('assets/icons holds exactly the design icons', () {
    final files = iconFiles(tokens);
    for (final MapEntry(key: asset, value: source) in files.entries) {
      expect(
        File(asset).readAsBytesSync(),
        File('../../design/$source').readAsBytesSync(),
        reason: '$asset differs from design/$source',
      );
    }
    final present = Directory(iconsAssetDir)
        .listSync()
        .map((e) => '$iconsAssetDir/${e.uri.pathSegments.last}');
    expect(present.toSet(), files.keys.toSet());
  });

  test('the generator rejects a token format it does not know', () {
    expect(
      () => generateTokensDart({...tokens, 'format': supportedFormat + 1}),
      throwsFormatException,
    );
  });

  test('normalizeForComparison ignores formatting only', () {
    expect(
      normalizeForComparison('f(\n  a,\n  b,\n)'),
      normalizeForComparison('f(a, b)'),
    );
    expect(
      normalizeForComparison('f(a, b)'),
      isNot(normalizeForComparison('f(a, c)')),
    );
  });
}
