import 'package:go_router/go_router.dart';

import 'log_routine_screen.dart';
import 'train_screen.dart';

/// The Train tab's routes.
abstract final class TrainRoutes {
  /// The Train tab.
  static const train = '/train';

  /// Log a routine for the strength session [session], or for the latest one without a routine when null.
  static String log([String? session]) => session == null
      ? '/train/log'
      : '/train/log?session=${Uri.encodeQueryComponent(session)}';
}

/// The Train tab and Log a routine under it.
GoRoute trainRoute() => GoRoute(
  path: TrainRoutes.train,
  builder: (context, state) => const TrainRoute(),
  routes: [
    GoRoute(
      path: 'log',
      builder: (context, state) =>
          LogRoutineRoute(sessionId: state.uri.queryParameters['session']),
    ),
  ],
);
