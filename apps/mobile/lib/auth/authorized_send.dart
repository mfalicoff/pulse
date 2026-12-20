/// Requests the generated client can't make, because they stream their body (the account export's download, the
/// MacroFactor import's upload), sent with the session's access token as [apiProvider] sends the others.
library;

import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:http/http.dart' as http;

import '../api/api_client.dart';
import 'auth.dart';

/// Sends the request [build] makes for the API [path] (such as `/api/v1/me/export`) with the access token. On a
/// `401` it renews the token once and sends a new request from [build]; when the server refuses that one too, the
/// app signs out and this throws [SessionExpiredException]. Throws [NotSignedInException] when signed out, and
/// [NetworkException] when the server can't be reached. Any other status is returned for the caller to read.
Future<http.StreamedResponse> sendAuthorized(
  Ref ref,
  String path,
  http.BaseRequest Function(Uri url) build,
) async {
  final auth = ref.read(authProvider.notifier);
  final server = (await auth.current()).server;
  if (server == null) throw const NotSignedInException();
  final base = server.path.endsWith('/')
      ? server.path.substring(0, server.path.length - 1)
      : server.path;
  final url = server.replace(path: '$base$path');

  Future<http.StreamedResponse> send(String token) async {
    final request = build(url)..headers['authorization'] = 'Bearer $token';
    try {
      return await ref.read(httpClientProvider).send(request);
    } on http.ClientException {
      throw const NetworkException('connection');
    } on SocketException {
      throw const NetworkException('connection');
    }
  }

  var token = await auth.accessToken();
  var response = await send(token);
  if (response.statusCode != 401) return response;
  await response.stream.drain<void>();
  token = await auth.renewAfterRejected(token);
  response = await send(token);
  if (response.statusCode != 401) return response;
  await response.stream.drain<void>();
  await auth.expire();
  throw const SessionExpiredException();
}

/// The [ApiException] for a response that isn't the one asked for, from its contract `Error` body.
Future<ApiException> apiExceptionOf(http.StreamedResponse response) async =>
    ApiException.fromResponse(
      ApiResponse(
        response.statusCode,
        await response.stream.bytesToString(),
        headers: response.headers,
      ),
    );
