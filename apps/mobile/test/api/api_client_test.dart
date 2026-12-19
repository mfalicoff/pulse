import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:pulse/api/api_client.dart';

/// Records what the generated client sends, and answers with [response].
class RecordingTransport implements ApiTransport {
  RecordingTransport(this.response);

  ApiResponse response;
  final sent = <ApiRequest>[];

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    sent.add(request);
    return response;
  }
}

/// Sends through [inner] as if signed in, for operations that need the token.
class _Authenticated implements ApiTransport {
  _Authenticated(this.inner);

  final HttpApiTransport inner;

  @override
  Future<ApiResponse> send(ApiRequest request) =>
      inner.send(request, accessToken: 'access-1');
}

ApiResponse json(int status, Object body) =>
    ApiResponse(status, jsonEncode(body));

const _session = {
  'token_type': 'Bearer',
  'access_token': 'access-1',
  'access_expires_at': '2026-03-02T06:30:00Z',
  'refresh_token': 'refresh-1',
  'refresh_expires_at': '2026-05-01T06:15:00Z',
  'device_id': 'dev-1',
  'account': {
    'id': 'acct-1',
    'email': 'runner@example.com',
    'is_admin': false,
    'created_at': '2026-01-05T08:00:00Z',
  },
};

void main() {
  group('the generated client', () {
    test(
      'sends a JSON body without the token where the contract says so',
      () async {
        final transport = RecordingTransport(json(200, _session));
        final session = await PulseApi(transport).signIn(
          const SignInRequest(
            email: 'runner@example.com',
            password: 'correct horse',
            deviceName: 'Test phone',
          ),
        );

        final request = transport.sent.single;
        expect(request.method, 'POST');
        expect(request.path, '/api/v1/auth/sign-in');
        expect(request.authenticated, isFalse);
        expect(request.body, {
          'email': 'runner@example.com',
          'password': 'correct horse',
          'device_name': 'Test phone',
        });
        expect(session.accessExpiresAt, DateTime.utc(2026, 3, 2, 6, 30));
        expect(session.account.email, 'runner@example.com');
        final again = Session.fromJson(session.toJson());
        expect(again.accessExpiresAt, session.accessExpiresAt);
        expect(again.account.toJson(), session.account.toJson());
        expect(
          session.toJson()['access_expires_at'],
          '2026-03-02T06:30:00.000Z',
        );
      },
    );

    test('authenticated operations ask for the token', () async {
      final transport = RecordingTransport(json(200, {'devices': []}));
      await PulseApi(transport).listDevices();
      expect(transport.sent.single.authenticated, isTrue);
    });

    test('encodes path parameters and returns nothing for 204', () async {
      final transport = RecordingTransport(ApiResponse(204, ''));
      await PulseApi(transport).revokeDevice('dev/1 a');
      expect(transport.sent.single.method, 'DELETE');
      expect(transport.sent.single.path, '/api/v1/devices/dev%2F1%20a');
    });

    test('leaves out optional fields that are not set', () async {
      final transport = RecordingTransport(
        json(201, {
          'id': 'inv-1',
          'code': 'ABCD-EFGH-JKMN-PQRS',
          'created_at': '2026-03-02T06:15:00Z',
          'expires_at': '2026-03-09T06:15:00Z',
        }),
      );
      await PulseApi(transport).createInvite();
      expect(transport.sent.single.body, isNull);
      await PulseApi(transport).createInvite(body: const InviteRequest());
      expect(transport.sent.last.body, <String, dynamic>{});
      await PulseApi(transport)
          .createInvite(body: const InviteRequest(expiresInDays: 3));
      expect(transport.sent.last.body, {'expires_in_days': 3});
    });

    test('reads enums and open maps', () async {
      final transport = RecordingTransport(
        json(200, {
          'status': 'not_ready',
          'checks': {'database': 'ok', 'planner': 'failing', 'cache': 'ok'},
        }),
      );
      final readiness = await PulseApi(transport).getReadyz();
      expect(readiness.status, ReadinessStatus.notReady);
      expect(readiness.checks.planner, CheckStatus.failing);
      expect(readiness.checks.additionalProperties, {'cache': CheckStatus.ok});
      expect(readiness.toJson()['checks'], {
        'database': 'ok',
        'planner': 'failing',
        'cache': 'ok',
      });
    });

    test(
      'a body that breaks the contract is a FormatException naming the field',
      () async {
        final transport = RecordingTransport(
          json(200, {..._session, 'access_expires_at': 7}),
        );
        await expectLater(
          PulseApi(transport)
              .refreshSession(const RefreshRequest(refreshToken: 'r')),
          throwsA(
            isA<FormatException>().having(
              (e) => e.message,
              'message',
              contains('refreshSession.access_expires_at'),
            ),
          ),
        );
      },
    );

    test('an error response is an ApiException with its code', () async {
      final transport = RecordingTransport(
        json(400, {
          'code': 'invalid_request',
          'message': 'Refused.',
          'request_id': 'req-1',
          'fields': [
            {'field': 'password', 'message': 'Too short.'},
          ],
        }),
      );
      final error = await PulseApi(transport)
          .register(
            const RegisterRequest(
              email: 'runner@example.com',
              password: 'short',
              deviceName: 'Test phone',
            ),
          )
          .then<ApiException?>(
            (_) => null,
            onError: (Object e) => e as ApiException,
          );
      expect(error!.statusCode, 400);
      expect(error.code, 'invalid_request');
      expect(error.error.fields!.single.field, 'password');
      expect(error.isTransient, isFalse);
      expect(error.toString(), isNot(contains('Refused')));
    });

    test('an error that is not the contract\'s still has a code', () {
      final error = ApiException.fromResponse(
        ApiResponse(
          502,
          '<html>Bad gateway</html>',
          headers: {'x-request-id': 'r'},
        ),
      );
      expect(error.code, 'http_502');
      expect(error.error.requestId, 'r');
      expect(error.isTransient, isTrue);
    });
  });

  group('HttpApiTransport', () {
    test(
      'joins the server address and the path, and sends JSON and the token',
      () async {
        late http.Request seen;
        final client = MockClient((request) async {
          seen = request;
          return http.Response('{}', 200, headers: {'X-Request-Id': 'req-9'});
        });
        final response =
            await HttpApiTransport(
              client,
              Uri.parse('https://example.com/pulse'),
            ).send(
              const ApiRequest(
                'POST',
                '/api/v1/things',
                body: {'a': 1},
                query: {'q': 'x y'},
              ),
              accessToken: 'tok',
            );

        expect(
          seen.url.toString(),
          'https://example.com/pulse/api/v1/things?q=x+y',
        );
        expect(seen.headers['authorization'], 'Bearer tok');
        expect(seen.headers['content-type'], startsWith('application/json'));
        expect(seen.body, '{"a":1}');
        expect(response.headers['x-request-id'], 'req-9');
      },
    );

    test('keeps a download\'s bytes as they came', () async {
      // A zip archive starts with PK and holds bytes that aren't UTF-8.
      final archive = [0x50, 0x4b, 0x03, 0x04, 0xff, 0xfe, 0x00, 0x80];
      final client = MockClient(
        (request) async => http.Response.bytes(
          archive,
          200,
          headers: {'content-type': 'application/zip'},
        ),
      );
      final transport = HttpApiTransport(
        client,
        Uri.parse('https://example.com'),
      );
      final api = PulseApi(_Authenticated(transport));
      expect(await api.exportAccount(), archive);
    });

    test('a failed connection is a NetworkException', () async {
      final client = MockClient(
        (_) async => throw http.ClientException('down'),
      );
      await expectLater(
        HttpApiTransport(
          client,
          Uri.parse('https://example.com'),
        ).send(const ApiRequest('GET', '/healthz', authenticated: false)),
        throwsA(isA<NetworkException>()),
      );
    });

    test(
      'a server that does not answer in time is a NetworkException',
      () async {
        final client = MockClient(
          (_) => Future.delayed(
            const Duration(seconds: 1),
            () => http.Response('{}', 200),
          ),
        );
        await expectLater(
          HttpApiTransport(
            client,
            Uri.parse('https://example.com'),
            timeout: const Duration(milliseconds: 10),
          ).send(const ApiRequest('GET', '/healthz', authenticated: false)),
          throwsA(
            isA<NetworkException>().having(
              (e) => e.reason,
              'reason',
              'timeout',
            ),
          ),
        );
      },
    );
  });
}
