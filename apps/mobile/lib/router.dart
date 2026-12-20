import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import 'auth/auth.dart';
import 'connect/connect_screen.dart';
import 'connect/routes.dart';
import 'onboarding/create_account_screen.dart';
import 'onboarding/routes.dart';
import 'onboarding/server_screen.dart';
import 'onboarding/sign_in_screen.dart';
import 'onboarding/welcome_screen.dart';
import 'routines/routes.dart';
import 'settings/account_screen.dart';
import 'settings/admin_screen.dart';
import 'settings/cycle_screen.dart';
import 'settings/delete_screen.dart';
import 'settings/devices_screen.dart';
import 'settings/export_screen.dart';
import 'settings/notifications_screen.dart';
import 'settings/routes.dart';
import 'settings/settings_screen.dart';
import 'settings/units_screen.dart';
import 'train/train_routes.dart';
import 'widgets/pulse_tab_bar.dart';
import 'zones/zones_screen.dart';

/// The app's routes. Screens are added by their own issues, each built from its design card in `design/cards`.
///
/// Until the app is signed in, only the onboarding routes open: the first launch starts on Welcome, and a phone that
/// knows its server (signed out, or its session expired) starts on Sign in. Signing in leaves onboarding for `/`.
final routerProvider = Provider<GoRouter>((ref) {
  final auth = ValueNotifier<AsyncValue<AuthState>>(ref.read(authProvider));
  ref
    ..listen(authProvider, (_, next) => auth.value = next)
    ..onDispose(auth.dispose);

  final router = GoRouter(
    refreshListenable: auth,
    redirect: (context, state) =>
        onboardingRedirect(auth.value, state.uri.path) ??
        adminRedirect(auth.value, state.uri.path),
    routes: [
      GoRoute(path: '/', builder: (context, state) => const StartPage()),
      GoRoute(
        path: OnboardingRoutes.welcome,
        builder: (context, state) => const WelcomeScreen(),
      ),
      GoRoute(
        path: OnboardingRoutes.server,
        builder: (context, state) => const ServerScreen(),
      ),
      GoRoute(
        path: OnboardingRoutes.signIn,
        builder: (context, state) => const SignInScreen(),
      ),
      GoRoute(
        path: OnboardingRoutes.create,
        builder: (context, state) => CreateAccountScreen(
          first: state.uri.queryParameters['first'] == 'true',
        ),
      ),
      GoRoute(
        path: ConnectRoutes.connect,
        builder: (context, state) => ConnectRoute(
          explain: state.uri.queryParameters['explain'] == 'true',
        ),
      ),
      routinesRoute(),
      trainRoute(),
      for (final (path, screen) in const [
        (SettingsRoutes.settings, SettingsRoute()),
        (SettingsRoutes.account, AccountRoute()),
        (SettingsRoutes.devices, DevicesRoute()),
        (SettingsRoutes.notifications, NotificationsRoute()),
        (SettingsRoutes.units, UnitsRoute()),
        (SettingsRoutes.cycle, CycleRoute()),
        (SettingsRoutes.export, ExportRoute()),
        (SettingsRoutes.delete, DeleteAccountRoute()),
        (SettingsRoutes.admin, AdminRoute()),
        (SettingsRoutes.zones, ZonesRoute()),
      ])
        GoRoute(path: path, builder: (context, state) => screen),
    ],
  );
  ref.onDispose(router.dispose);
  return router;
});

/// Where the app goes instead of [path] for the sign-in state [auth], or null to stay.
String? onboardingRedirect(AsyncValue<AuthState> auth, String path) {
  final state = auth.value;
  // Still reading the stored session: stay on the empty start page until it's known.
  if (state == null) return auth.hasError ? OnboardingRoutes.welcome : null;
  final onboarding = OnboardingRoutes.contains(path);
  if (state.signedIn) return onboarding ? '/' : null;
  if (!onboarding) {
    return state.server == null
        ? OnboardingRoutes.welcome
        : OnboardingRoutes.signIn;
  }
  // Sign-in and sign-up need a chosen server.
  if (state.server == null &&
      (path == OnboardingRoutes.signIn || path == OnboardingRoutes.create)) {
    return OnboardingRoutes.server;
  }
  return null;
}

/// Keeps everyone but the admin out of the admin's screen: they go to Settings instead.
String? adminRedirect(AsyncValue<AuthState> auth, String path) {
  if (path != SettingsRoutes.admin) return null;
  final account = auth.value?.account;
  return account != null && !account.isAdmin ? SettingsRoutes.settings : null;
}

/// The signed-in start route: the app background and the tab bar, until the Today screen replaces it with the screen
/// its design card describes.
class StartPage extends StatelessWidget {
  const StartPage({super.key});

  @override
  Widget build(BuildContext context) => Scaffold(
    body: Align(
      alignment: Alignment.bottomCenter,
      child: Padding(
        padding: EdgeInsets.only(
          bottom: 16 + MediaQuery.paddingOf(context).bottom,
        ),
        child: const PulseTabBar(current: PulseTab.today),
      ),
    ),
  );
}
