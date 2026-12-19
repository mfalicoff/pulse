import 'package:go_router/go_router.dart';

import 'routine_edit_screen.dart';
import 'routines_screen.dart';

/// The routines routes. Train and Settings open the list; the list opens a routine.
abstract final class RoutineRoutes {
  /// The list, opened from Train. Settings opens [fromSettings].
  static const list = '/routines';

  /// The list opened from Settings, so its back link says so.
  static const fromSettings = '/routines?from=settings';

  /// A new routine.
  static const create = '/routines/new';

  /// The routine [id].
  static String edit(String id) => '/routines/${Uri.encodeComponent(id)}';
}

/// The routines list and the routine editor under it.
GoRoute routinesRoute() => GoRoute(
  path: RoutineRoutes.list,
  builder: (context, state) => RoutinesScreen(
    back: state.uri.queryParameters['from'] == 'settings'
        ? 'Settings'
        : 'Train',
  ),
  routes: [
    GoRoute(
      path: 'new',
      builder: (context, state) => const RoutineEditScreen(),
    ),
    GoRoute(
      path: ':id',
      builder: (context, state) =>
          RoutineEditScreen(routineId: state.pathParameters['id']),
    ),
  ],
);
