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
      for (final content in <Map<String, dynamic>>[
        {
          'text/plain': {
            'schema': {'type': 'string'},
          },
        },
        {
          'application/zip': {
            'schema': {'type': 'string', 'format': 'binary'},
          },
          'application/gzip': {
            'schema': {'type': 'string', 'format': 'binary'},
          },
        },
      ])
        {
          '/a': {
            'get': op({
              'responses': {
                '200': {'description': 'a file', 'content': content},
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

  test('a binary download returns its bytes', () {
    final out = generateApiDart(
      minimal(
        paths: {
          '/archive': {
            'get': {
              'operationId': 'getArchive',
              'responses': {
                '200': {
                  'description': 'An archive.',
                  'content': {
                    'application/zip': {
                      'schema': {'type': 'string', 'format': 'binary'},
                    },
                  },
                },
              },
            },
          },
        },
      ),
    );
    expect(out, contains("import 'dart:typed_data';"));
    expect(out, contains('Future<Uint8List> getArchive() async {'));
    expect(out, contains('return response.bodyBytes;'));
    expect(
      generateApiDart(minimal()),
      isNot(contains('dart:typed_data')),
      reason: 'only a client with a download imports it',
    );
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

  test('an enum in the path goes by its wire value', () {
    final out = generateApiDart(
      minimal(
        schemas: {
          'Kind': {
            'type': 'string',
            'enum': ['heart_rate', 'power'],
          },
        },
        paths: {
          '/zones/{kind}': {
            'put': {
              'operationId': 'putZones',
              'parameters': [
                {
                  'name': 'kind',
                  'in': 'path',
                  'required': true,
                  'schema': {r'$ref': '#/components/schemas/Kind'},
                },
              ],
              'responses': {
                '204': {'description': 'ok'},
              },
            },
          },
        },
      ),
    );
    expect(out, contains(r"'/zones/${Uri.encodeComponent(kind.value)}'"));
  });

  test('optional query parameters are left out when null', () {
    final out = generateApiDart(
      minimal(
        paths: {
          '/a': {
            'get': {
              'operationId': 'getA',
              'parameters': [
                {
                  'name': 'date',
                  'in': 'query',
                  'schema': {'type': 'string'},
                },
                {
                  'name': 'limit',
                  'in': 'query',
                  'schema': {'type': 'integer'},
                },
              ],
              'responses': {
                '204': {'description': 'ok'},
              },
            },
          },
        },
      ),
    );
    expect(out, contains('Future<void> getA({String? date, int? limit})'));
    expect(out, contains("'date': ?date,"));
    expect(out, contains("if (limit case final v?) 'limit': v.toString(),"));
  });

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
