import 'package:go_router/go_router.dart';

import 'workout_screen.dart';

/// The workout detail screens' route.
abstract final class WorkoutRoutes {
  /// The workout [id] (`<source>:<source_id>`), opened from Strain's [date] when set.
  static String detail(String id, [String? date]) =>
      '/workouts/${Uri.encodeComponent(id)}'
      '${date == null ? '' : '?date=${Uri.encodeQueryComponent(date)}'}';
}

/// A workout's detail: strength, walk or hike, swim, or any other workout.
GoRoute workoutRoute() => GoRoute(
  path: '/workouts/:id',
  builder: (context, state) => WorkoutRoute(
    id: state.pathParameters['id']!,
    date: state.uri.queryParameters['date'],
  ),
);
