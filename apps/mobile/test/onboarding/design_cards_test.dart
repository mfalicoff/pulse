// The Welcome and sign-in screens against their design cards, with the cards' invented data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/onboarding/create_account_screen.dart';
import 'package:pulse/onboarding/server_screen.dart';
import 'package:pulse/onboarding/sign_in_screen.dart';
import 'package:pulse/onboarding/welcome_screen.dart';
import 'package:pulse/storage/json_store.dart';

import '../design_cards/design_cards.dart';
import '../support/fake_server.dart';

/// The cards' server, as chosen on the phone.
const _server = 'https://pulse.example.net';

/// The screen inside a provider scope whose chosen server is the card's, with an invented server behind it.
Widget _scoped(Widget screen) {
  final store = MemoryJsonStore()..values[AuthController.serverKey] = _server;
  final server = FakePulseServer(now: TestClock().call);
  return ProviderScope(
    overrides: [
      httpClientProvider.overrideWithValue(server.client),
      sessionStoreProvider.overrideWithValue(MemorySessionStore()),
      jsonStoreProvider.overrideWithValue(store),
      deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
    ],
    child: screen,
  );
}

void main() {
  testDesignCard('welcome', (state) => const WelcomeScreen());

  testDesignCard(
    'sign-in',
    (state) => _scoped(switch (state.state) {
      'server' => ServerScreen(
        initialAddress: _server,
        found: FoundServer(
          Uri.parse(_server),
          const ServerStatus(setupRequired: false),
        ),
      ),
      'server-error' => const ServerScreen(
        initialAddress: _server,
        problem: ServerProblem.unreachable,
      ),
      'sign-in' => const SignInScreen(
        initialEmail: 'alex@example.com',
        initialPassword: 'twelve-chars',
        focus: SignInField.password,
      ),
      'sign-in-error' => const SignInScreen(
        initialEmail: 'alex@example.com',
        initialPassword: 'twelve-chars',
        focus: SignInField.password,
        problem: SignInProblem.wrongCredentials,
      ),
      'create' => const CreateAccountScreen(
        initialInvite: 'K7QD-82MX',
        initialName: 'Alex',
        initialEmail: 'alex@example.com',
        initialPassword: 'fourteen-chars',
        focus: CreateAccountField.password,
      ),
      'create-invalid' => const CreateAccountScreen(
        initialInvite: 'K7QD-82MX',
        initialName: 'Alex',
        initialEmail: 'alex@example.com',
        initialPassword: 'fourteen-chars',
        focus: CreateAccountField.password,
        inviteRefused: true,
      ),
      'first-admin' => const CreateAccountScreen(
        first: true,
        initialName: 'Alex',
        initialEmail: 'alex@example.com',
        initialPassword: 'fourteen-chars',
        focus: CreateAccountField.password,
      ),
      _ => throw ArgumentError(state.state),
    }),
  );
}
