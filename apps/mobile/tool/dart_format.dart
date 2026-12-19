/// Runs the SDK's `dart format` on generated code, with the package's language version and page width.
library;

import 'dart:io';

/// Formats [source] as [fileName] with the SDK's `dart format`, the same formatter the checks run.
Future<String> formatDart(String source, String fileName) async {
  final dir = await Directory.systemTemp.createTemp('pulse_gen');
  try {
    // Inside the package, so the formatter reads its language version and page width from pubspec and
    // analysis_options; written to a temporary file so a failed run leaves the committed file alone.
    final tmp = File('${dir.path}/$fileName');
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
