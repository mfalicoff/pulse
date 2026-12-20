import 'package:go_router/go_router.dart';

import 'recovery_screen.dart';
import 'sleep_screen.dart';
import 'strain_screen.dart';

/// The score detail screens' routes. Each takes an optional `date` (`2026-12-18`); without one it shows today.
abstract final class ScoreRoutes {
  static const recovery = '/recovery';
  static const strain = '/strain';

  /// The Sleep tab, and Sleep detail from Today.
  static const sleep = '/sleep';

  /// [path] for [date], or for today when null.
  static String on(String path, [String? date]) =>
      date == null ? path : '$path?date=${Uri.encodeQueryComponent(date)}';
}

/// The Recovery, Strain and Sleep routes.
List<GoRoute> scoreRoutes() => [
  GoRoute(
    path: ScoreRoutes.recovery,
    builder: (context, state) =>
        RecoveryRoute(date: state.uri.queryParameters['date']),
  ),
  GoRoute(
    path: ScoreRoutes.strain,
    builder: (context, state) =>
        StrainRoute(date: state.uri.queryParameters['date']),
  ),
  GoRoute(
    path: ScoreRoutes.sleep,
    builder: (context, state) =>
        SleepRoute(date: state.uri.queryParameters['date']),
  ),
];
