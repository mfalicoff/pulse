/// Writes `lib/api/api.g.dart` from `contracts/openapi.yaml`.
///
/// Run from `apps/mobile`:
///
///     dart run tool/generate_api.dart          # regenerate
///     dart run tool/generate_api.dart --check  # exit 1 if the committed file is out of date
library;

import 'dart:io';

import 'api_generator.dart';
import 'dart_format.dart';
import 'openapi_yaml.dart';

Future<void> main(List<String> args) async {
  final check = args.contains('--check');
  final contract = File(openApiPath);
  if (!contract.existsSync()) {
    stderr.writeln('Run this from apps/mobile: $openApiPath not found');
    exit(2);
  }
  final expected = await formatDart(
    generateApiDart(loadOpenApi(await contract.readAsString())),
    'api.g.dart',
  );
  final file = File(generatedApiPath);
  if (file.existsSync() && await file.readAsString() == expected) {
    stdout.writeln('The API client is up to date with contracts/openapi.yaml.');
  } else if (check) {
    stderr.writeln(
      '$generatedApiPath is out of date with contracts/openapi.yaml. '
      'Run `dart run tool/generate_api.dart` from apps/mobile and commit the result.',
    );
    exit(1);
  } else {
    await file.parent.create(recursive: true);
    await file.writeAsString(expected);
    stdout.writeln('Wrote $generatedApiPath');
  }
}
