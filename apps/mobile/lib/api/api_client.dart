/// The hand-written runtime under the generated client (`api.g.dart`): the request and response types, the
/// transport the client sends through, and the exceptions it throws.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:http/http.dart' as http;

import 'api.g.dart';

export 'api.g.dart';

/// A request to `pulse-api`. [path] carries the `/api/v1` prefix itself, as in the contract.
class ApiRequest {
  const ApiRequest(
    this.method,
    this.path, {
    this.query = const {},
    this.headers = const {},
    this.body,
    this.authenticated = true,
  });

  final String method;
  final String path;
  final Map<String, String> query;

  /// Headers the operation takes, such as `Idempotency-Key`.
  final Map<String, String> headers;

  /// The JSON body, if any.
  final Object? body;

  /// Whether the request carries the access token.
  final bool authenticated;
}

/// A response from `pulse-api`.
class ApiResponse {
  ApiResponse(
    this.statusCode,
    this.body, {
    this.headers = const {},
    Uint8List? bodyBytes,
  }) : bodyBytes = bodyBytes ?? Uint8List.fromList(utf8.encode(body));

  final int statusCode;

  /// The body as text (UTF-8).
  final String body;

  /// The body as it came, for a download (the account export's zip archive).
  final Uint8List bodyBytes;

  /// Header names in lower case.
  final Map<String, String> headers;

  /// The body decoded as JSON, or null when it is empty.
  late final Object? json = body.isEmpty ? null : jsonDecode(body);

  bool get isSuccess => statusCode >= 200 && statusCode < 300;
}

/// Sends [ApiRequest]s. [HttpApiTransport] is the real one; the auth layer wraps it to add and renew tokens.
abstract interface class ApiTransport {
  /// Sends [request]. Throws [NetworkException] when the server could not be reached or did not answer in time;
  /// any HTTP status, error or not, comes back as an [ApiResponse].
  Future<ApiResponse> send(ApiRequest request);
}

/// The server answered with an error. [code] is the contract's stable error code (`unauthorized`,
/// `invalid_credentials`…); the app branches on it.
class ApiException implements Exception {
  ApiException(this.statusCode, this.error);

  /// Reads the contract's `Error` body, or makes one from the status when the body isn't one (a proxy's error page,
  /// `/readyz`'s body).
  factory ApiException.fromResponse(ApiResponse response) {
    ApiError? error;
    try {
      final json = response.json;
      if (json is Map<String, dynamic>) error = ApiError.fromJson(json);
    } on FormatException {
      // Not an Error body: fall through.
    }
    return ApiException(
      response.statusCode,
      error ??
          ApiError(
            code: 'http_${response.statusCode}',
            message: 'The server answered ${response.statusCode}.',
            requestId: response.headers['x-request-id'] ?? '',
          ),
    );
  }

  final int statusCode;
  final ApiError error;

  String get code => error.code;

  /// Whether retrying the same request later may work: the server or a proxy was unavailable, or asked to wait.
  bool get isTransient =>
      statusCode >= 500 || statusCode == 408 || statusCode == 429;

  // Never the message: it is for people, and kept out of logs to be safe.
  @override
  String toString() =>
      'ApiException($statusCode, $code, request ${error.requestId})';
}

/// The server could not be reached, or did not answer in time. Nothing is known about whether a write arrived.
class NetworkException implements Exception {
  const NetworkException(this.reason);

  /// What failed, without the address or any data (`timeout`, `connection`).
  final String reason;

  @override
  String toString() => 'NetworkException($reason)';
}

/// Sends requests over HTTP to the server at [baseUri]. It adds no token by itself: the auth layer's transport
/// passes one in. Used alone, it serves the requests that need no authentication.
class HttpApiTransport implements ApiTransport {
  HttpApiTransport(
    this._client,
    this.baseUri, {
    this.timeout = const Duration(seconds: 20),
  });

  final http.Client _client;

  /// The server's address, as the user entered it (`https://pulse.example.com`, maybe with a path prefix).
  final Uri baseUri;
  final Duration timeout;

  /// Sends [request], with `Authorization: Bearer [accessToken]` when given.
  @override
  Future<ApiResponse> send(ApiRequest request, {String? accessToken}) async {
    final base = baseUri.path.endsWith('/')
        ? baseUri.path.substring(0, baseUri.path.length - 1)
        : baseUri.path;
    final uri = baseUri.replace(
      path: '$base${request.path}',
      queryParameters: request.query.isEmpty ? null : request.query,
    );
    final httpRequest = http.Request(request.method, uri)
      ..headers.addAll(request.headers)
      ..headers['accept'] = 'application/json';
    if (accessToken != null) {
      httpRequest.headers['authorization'] = 'Bearer $accessToken';
    }
    if (request.body != null) {
      httpRequest
        ..headers['content-type'] = 'application/json'
        ..body = jsonEncode(request.body);
    }
    try {
      final streamed = await _client.send(httpRequest).timeout(timeout);
      final bytes = await streamed.stream.toBytes().timeout(timeout);
      return ApiResponse(
        streamed.statusCode,
        utf8.decode(bytes, allowMalformed: true),
        bodyBytes: bytes,
        headers: {
          for (final e in streamed.headers.entries)
            e.key.toLowerCase(): e.value,
        },
      );
    } on TimeoutException {
      throw const NetworkException('timeout');
    } on SocketException {
      throw const NetworkException('connection');
    } on HandshakeException {
      throw const NetworkException('tls');
    } on http.ClientException {
      throw const NetworkException('connection');
    }
  }
}
