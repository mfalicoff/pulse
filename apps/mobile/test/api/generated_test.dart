import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import '../../tool/api_generator.dart';
import '../../tool/openapi_yaml.dart';
import '../../tool/theme_generator.dart' show normalizeForComparison;

/// Fails when `lib/api/api.g.dart` is out of date with `contracts/openapi.yaml`.
/// Fix: `dart run tool/generate_api.dart` from apps/mobile.
void main() {
  final spec = loadOpenApi(File(openApiPath).readAsStringSync());

  test('api.g.dart is generated from contracts/openapi.yaml', () {
    expect(
      normalizeForComparison(File(generatedApiPath).readAsStringSync()),
      normalizeForComparison(generateApiDart(spec)),
      reason: 'Run `dart run tool/generate_api.dart` from apps/mobile.',
    );
  });

  Map<String, dynamic> minimal({
    Map<String, dynamic> schemas = const {},
    Map<String, dynamic> paths = const {},
  }) => {
    'openapi': '3.1.0',
    'info': {'title': 'T', 'version': '1.0.0'},
    'paths': paths,
    'components': {'schemas': schemas},
  };

  test('refuses an OpenAPI version it was not written for', () {
    expect(
      () => generateApiDart({...minimal(), 'openapi': '3.0.3'}),
      throwsFormatException,
    );
  });

  test('refuses schema constructs it does not understand', () {
    for (final schema in <Map<String, dynamic>>[
      {
        'oneOf': [
          {'type': 'string'},
        ],
      },
      {
        'type': ['string', 'null'],
      },
      {
        'type': 'string',
        'enum': [1, 2],
      },
      {r'$ref': '#/components/schemas/Missing'},
      {
        'type': 'object',
        'required': ['a'],
        'properties': {
          'b': {'type': 'string'},
        },
      },
    ]) {
      expect(
        () => generateApiDart(minimal(schemas: {'S': schema})),
        throwsFormatException,
        reason: '$schema',
      );
    }
  });

  test('refuses operations it does not understand', () {
    Map<String, dynamic> op(Map<String, dynamic> extra) => {
      'operationId': 'op',
      'responses': {
        '204': {'description': 'ok'},
      },
      ...extra,
    };
    for (final paths in <Map<String, dynamic>>[
      {
        '/a': {
          'get': {
            'responses': {
              '200': {'description': 'no id'},
            },
          },
        },
      },
      {
        '/a': {
          'get': op({
            'responses': {
              '404': {'description': 'no 2xx'},
            },
          }),
        },
      },
      {
        '/a/{id}': {'get': op({})},
      },
      {
        '/a': {
          'get': op({
            'parameters': [
              {
                'name': 'x',
                'in': 'cookie',
                'schema': {'type': 'string'},
              },
            ],
          }),
        },
      },
      {
        '/a': {
          'get': op({
            'parameters': [
              {
                'name': 'x',
                'in': 'header',
                'schema': {'type': 'integer'},
              },
            ],
          }),
        },
      },
      {
        '/a': {
          'get': op({
            'parameters': [
              {r'$ref': '#/components/parameters/Missing'},
            ],
          }),
        },
      },
      {
        '/a': {
          'post': op({
            'requestBody': {
              'content': {
                'text/plain': {
                  'schema': {'type': 'string'},
                },
              },
            },
          }),
        },
      },
      {
        '/a': {'get': op({}), 'trace': op({})},
      },
      {
        '/a': {'get': op({})},
        '/b': {'get': op({})},
      },
    ]) {
      expect(
        () => generateApiDart(minimal(paths: paths)),
        throwsFormatException,
        reason: '$paths',
      );
    }
  });

  test(
    'header parameters, shared through components, become named arguments',
    () {
      final out = generateApiDart({
        ...minimal(
          paths: {
            '/a': {
              'put': {
                'operationId': 'putA',
                'parameters': [
                  {r'$ref': '#/components/parameters/Key'},
                ],
                'responses': {
                  '204': {'description': 'ok'},
                },
              },
            },
          },
        ),
        'components': {
          'schemas': <String, dynamic>{},
          'parameters': {
            'Key': {
              'name': 'Idempotency-Key',
              'in': 'header',
              'schema': {'type': 'string'},
            },
          },
        },
      });
      expect(out, contains('Future<void> putA({String? idempotencyKey})'));
      expect(out, contains("'Idempotency-Key': ?idempotencyKey"));
    },
  );

  test(
    'names that would hide dart:core or clash with keywords are renamed',
    () {
      final out = generateApiDart(
        minimal(
          schemas: {
            'Error': {
              'type': 'object',
              'properties': {
                'default': {'type': 'string'},
              },
            },
            'Kind': {
              'type': 'string',
              'enum': ['new', 'index', 'a_b'],
            },
          },
        ),
      );
      expect(out, contains('class ApiError {'));
      expect(out, contains(r'final String? default$;'));
      expect(out, contains("newValue('new')"));
      expect(out, contains("indexValue('index')"));
      expect(out, contains("aB('a_b')"));
    },
  );
}
