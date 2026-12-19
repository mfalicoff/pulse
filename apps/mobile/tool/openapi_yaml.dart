/// Reads `contracts/openapi.yaml` into plain Dart maps and lists, for `api_generator.dart`.
library;

import 'dart:convert';

import 'package:yaml/yaml.dart';

/// The contract as JSON-like maps, lists and scalars.
Map<String, dynamic> loadOpenApi(String yamlSource) =>
    jsonDecode(jsonEncode(loadYaml(yamlSource))) as Map<String, dynamic>;
