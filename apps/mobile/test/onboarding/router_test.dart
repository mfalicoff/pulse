import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/onboarding/routes.dart';
import 'package:pulse/router.dart';
import 'package:pulse/settings/routes.dart';

void main() {
  final server = Uri.parse('https://pulse.example.com');
  final session = StoredSession(
    server: server,
    session: Session(
      tokenType: 'Bearer',
      accessToken: 'access-1',
      accessExpiresAt: DateTime.utc(2026, 3, 2, 6, 30),
      refreshToken: 'refresh-1',
      refreshExpiresAt: DateTime.utc(2026, 5, 1),
      deviceId: 'dev-1',
      account: Account(
        id: 'acct-1',
        email: 'runner@example.com',
        isAdmin: true,
        createdAt: DateTime.utc(2026, 1, 5),
      ),
    ),
  );

  String? go(AuthState state, String path) =>
      onboardingRedirect(AsyncData(state), path);

  test('waits on the start page while the session loads', () {
    expect(onboardingRedirect(const AsyncLoading(), '/'), isNull);
  });

  test('a first launch starts on Welcome', () {
    expect(go(const AuthState(), '/'), OnboardingRoutes.welcome);
  });

  test('a phone that knows its server starts on Sign in', () {
    expect(go(AuthState(server: server), '/'), OnboardingRoutes.signIn);
    expect(
      go(AuthState(server: server, sessionExpired: true), '/'),
      OnboardingRoutes.signIn,
    );
  });

  test('onboarding screens stay open while signed out', () {
    for (final path in [OnboardingRoutes.welcome, OnboardingRoutes.server]) {
      expect(go(const AuthState(), path), isNull, reason: path);
    }
    for (final path in [OnboardingRoutes.signIn, OnboardingRoutes.create]) {
      expect(go(AuthState(server: server), path), isNull, reason: path);
    }
  });

  test('sign-in and sign-up need a chosen server', () {
    for (final path in [OnboardingRoutes.signIn, OnboardingRoutes.create]) {
      expect(go(const AuthState(), path), OnboardingRoutes.server);
    }
  });

  test('signed in, onboarding leads to the start route', () {
    final signedIn = AuthState(server: server, session: session);
    expect(go(signedIn, OnboardingRoutes.signIn), '/');
    expect(go(signedIn, OnboardingRoutes.welcome), '/');
    expect(go(signedIn, '/'), isNull);
  });

  test('only the admin opens Users and invites', () {
    final admin = AuthState(server: server, session: session);
    expect(adminRedirect(AsyncData(admin), SettingsRoutes.admin), isNull);
    final member = AuthState(
      server: server,
      session: StoredSession(
        server: server,
        session: Session(
          tokenType: 'Bearer',
          accessToken: 'access-2',
          accessExpiresAt: DateTime.utc(2026, 3, 2, 6, 30),
          refreshToken: 'refresh-2',
          refreshExpiresAt: DateTime.utc(2026, 5, 1),
          deviceId: 'dev-2',
          account: Account(
            id: 'acct-2',
            email: 'swimmer@example.com',
            isAdmin: false,
            createdAt: DateTime.utc(2026, 1, 6),
          ),
        ),
      ),
    );
    expect(
      adminRedirect(AsyncData(member), SettingsRoutes.admin),
      SettingsRoutes.settings,
    );
    expect(adminRedirect(AsyncData(member), SettingsRoutes.units), isNull);
  });
}
