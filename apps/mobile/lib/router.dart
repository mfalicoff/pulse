import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

/// The app's routes. Screens are added by their own issues, each built from its design card in `design/cards`.
final routerProvider = Provider<GoRouter>((ref) {
  final router = GoRouter(
    routes: [
      GoRoute(path: '/', builder: (context, state) => const StartPage()),
    ],
  );
  ref.onDispose(router.dispose);
  return router;
});

/// The empty start route: the app background and nothing else. The first screen issue replaces it with the
/// screen its design card describes.
class StartPage extends StatelessWidget {
  const StartPage({super.key});

  @override
  Widget build(BuildContext context) => const Scaffold();
}
