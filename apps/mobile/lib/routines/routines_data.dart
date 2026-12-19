/// The routines and the exercise catalogue, from `pulse-api`.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';

/// The account's routines, by name. Invalidate it after a routine or an exercise mapping changes.
final routinesProvider = FutureProvider.autoDispose<List<Routine>>(
  (ref) async => (await ref.watch(apiProvider).listRoutines()).routines,
);

/// Every exercise the account can pick: the catalogue, then the account's own.
final exercisesProvider = FutureProvider.autoDispose<List<Exercise>>(
  (ref) async => (await ref.watch(apiProvider).listExercises()).exercises,
);

/// How the screens word a request that failed: the server couldn't be reached, or it refused.
String problemMessage(Object error) => switch (error) {
  NetworkException() =>
    "Can't reach your Pulse server. Check your connection and try again.",
  SessionExpiredException() => 'Your session ended. Sign in again.',
  ApiException(statusCode: >= 500) =>
    'The server had a problem. Try again in a moment.',
  _ => 'The server refused it. Try again, or check the app is up to date.',
};
