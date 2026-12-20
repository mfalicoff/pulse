// Onboarding in the whole app, against an invented server: Welcome, the server address, signing in and creating an
// account, and where the app opens afterwards.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/app.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/connect/connect_screen.dart';
import 'package:pulse/onboarding/create_account_screen.dart';
import 'package:pulse/onboarding/server_screen.dart';
import 'package:pulse/onboarding/sign_in_screen.dart';
import 'package:pulse/onboarding/welcome_screen.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/today/today_screen.dart';
import 'package:pulse/widgets/pulse_controls.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;
  late MemoryJsonStore store;

  setUp(() {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    sessions = MemorySessionStore();
    store = MemoryJsonStore();
  });

  Future<ProviderContainer> pumpApp(WidgetTester tester) async {
    tester.view
      ..physicalSize = const Size(390, 844)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final container = testContainer(
      server: server,
      clock: clock,
      sessions: sessions,
      store: store,
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const PulseApp()),
    );
    await tester.pumpAndSettle();
    return container;
  }

  Finder field(String label) => find.descendant(
    of: find.widgetWithText(PulseTextField, label),
    matching: find.byType(TextField),
  );

  Future<void> tap(WidgetTester tester, String label) async {
    await tester.ensureVisible(find.text(label).last);
    await tester.tap(find.text(label).last);
    await tester.pumpAndSettle();
  }

  Future<void> chooseServer(WidgetTester tester) async {
    await tap(tester, 'Get started');
    await tester.enterText(field('Server address'), 'pulse.example.com');
    await tap(tester, 'Continue');
  }

  testWidgets('a first launch signs in from Welcome', (tester) async {
    await pumpApp(tester);
    expect(find.byType(WelcomeScreen), findsOneWidget);

    await chooseServer(tester);
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text('to pulse.example.com'), findsOneWidget);

    await tester.enterText(field('Email'), 'runner@example.com');
    await tester.enterText(field('Password'), 'correct horse');
    await tap(tester, 'Sign in');

    expect(find.byType(TodayScreen), findsOneWidget);
    expect(sessions.session?.session.account.email, 'runner@example.com');
    final signIn = server.requests.lastWhere(
      (r) => r.url.path == '/api/v1/auth/sign-in',
    );
    expect(signIn.body, contains('"device_name":"Test phone"'));
  });

  testWidgets('I already have an account also opens the server address', (
    tester,
  ) async {
    await pumpApp(tester);
    await tap(tester, 'I already have an account');
    expect(find.byType(ServerScreen), findsOneWidget);
    await tap(tester, 'Welcome');
    expect(find.byType(WelcomeScreen), findsOneWidget);
  });

  group('the server address', () {
    testWidgets('says when a Pulse server is found while typing', (
      tester,
    ) async {
      await pumpApp(tester);
      await tap(tester, 'Get started');
      await tester.enterText(field('Server address'), 'pulse.example.com');
      await tester.pump(ServerScreen.lookupDelay);
      await tester.pumpAndSettle();

      expect(find.text('Pulse server found'), findsOneWidget);
      expect(
        find.text('pulse.example.com · sign in or join with an invite'),
        findsOneWidget,
      );
      // Looking up doesn't choose the server.
      expect(store.values, isEmpty);
    });

    testWidgets('says when the address can\'t be reached', (tester) async {
      await pumpApp(tester);
      server.offline = true;
      await chooseServer(tester);

      expect(find.byType(ServerScreen), findsOneWidget);
      expect(find.text(ServerProblem.unreachable.message), findsOneWidget);

      server.offline = false;
      await tester.enterText(field('Server address'), 'pulse.example.com/');
      await tester.pump();
      expect(find.text(ServerProblem.unreachable.message), findsNothing);
      await tap(tester, 'Continue');
      expect(find.byType(SignInScreen), findsOneWidget);
    });

    testWidgets('says when the server\'s certificate isn\'t trusted', (
      tester,
    ) async {
      await pumpApp(tester);
      server.untrustedCertificate = true;
      await chooseServer(tester);

      expect(find.byType(ServerScreen), findsOneWidget);
      expect(find.text(ServerProblem.untrusted.message), findsOneWidget);
      expect(find.text(ServerProblem.unreachable.message), findsNothing);
    });

    testWidgets('says when something else answers', (tester) async {
      await pumpApp(tester);
      server.notPulse = true;
      await chooseServer(tester);
      expect(find.text(ServerProblem.notPulse.message), findsOneWidget);
    });

    testWidgets('refuses an empty or malformed address without asking', (
      tester,
    ) async {
      await pumpApp(tester);
      await tap(tester, 'Get started');
      await tap(tester, 'Continue');
      expect(find.text(ServerProblem.empty.message), findsOneWidget);
      await tester.enterText(
        field('Server address'),
        'ftp://pulse.example.com',
      );
      await tap(tester, 'Continue');
      expect(
        find.text(ServerProblem.unsupportedScheme.message),
        findsOneWidget,
      );
      expect(server.requests, isEmpty);
    });
  });

  group('signing in', () {
    testWidgets('a wrong password marks both fields', (tester) async {
      await pumpApp(tester);
      await chooseServer(tester);
      await tester.enterText(field('Email'), 'runner@example.com');
      await tester.enterText(field('Password'), 'wrong horse');
      await tap(tester, 'Sign in');

      expect(find.text('Email or password is wrong'), findsOneWidget);
      for (final label in ['Email', 'Password']) {
        expect(
          tester.widget<PulseTextField>(
            find.widgetWithText(PulseTextField, label),
          ),
          isA<PulseTextField>().having((f) => f.error, 'error', isTrue),
        );
      }
      expect(sessions.session, isNull);

      await tester.enterText(field('Password'), 'correct horse');
      await tester.pump();
      expect(find.text('Email or password is wrong'), findsNothing);
    });

    testWidgets('says when the server can\'t be reached', (tester) async {
      await pumpApp(tester);
      await chooseServer(tester);
      server.offline = true;
      await tester.enterText(field('Email'), 'runner@example.com');
      await tester.enterText(field('Password'), 'correct horse');
      await tap(tester, 'Sign in');
      expect(find.text("Can't reach pulse.example.com"), findsOneWidget);
    });

    testWidgets('empty fields are marked without asking the server', (
      tester,
    ) async {
      await pumpApp(tester);
      await chooseServer(tester);
      final before = server.requests.length;
      await tap(tester, 'Sign in');
      expect(server.requests.length, before);
      expect(
        tester
            .widget<PulseTextField>(
              find.widgetWithText(PulseTextField, 'Email'),
            )
            .error,
        isTrue,
      );
    });

    testWidgets('the password can be shown', (tester) async {
      await pumpApp(tester);
      await chooseServer(tester);
      await tester.enterText(field('Password'), 'correct horse');
      expect(tester.widget<TextField>(field('Password')).obscureText, isTrue);
      await tap(tester, 'Show');
      expect(tester.widget<TextField>(field('Password')).obscureText, isFalse);
    });

    testWidgets('after an expired session the app opens on Sign in', (
      tester,
    ) async {
      final container = await pumpApp(tester);
      await chooseServer(tester);
      await tester.enterText(field('Email'), 'runner@example.com');
      await tester.enterText(field('Password'), 'correct horse');
      await tap(tester, 'Sign in');
      expect(find.byType(TodayScreen), findsOneWidget);

      await container.read(authProvider.notifier).expire();
      await tester.pumpAndSettle();

      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.text('Signed out'), findsOneWidget);
    });
  });

  group('creating an account', () {
    Future<void> openCreate(WidgetTester tester) async {
      await pumpApp(tester);
      await chooseServer(tester);
      await tap(tester, 'I have an invite code');
      expect(find.byType(CreateAccountScreen), findsOneWidget);
    }

    Future<void> fill(
      WidgetTester tester, {
      String invite = 'ABCD-EFGH-JKMN-PQRS',
      String email = 'cyclist@example.com',
      String password = 'staple battery',
    }) async {
      await tester.enterText(field('Invite code'), invite);
      await tester.enterText(field('Email'), email);
      await tester.enterText(field('Password'), password);
    }

    testWidgets('with an invite code signs in', (tester) async {
      await openCreate(tester);
      await fill(tester);
      await tap(tester, 'Create account');

      // A new account goes on to connect its data.
      expect(find.byType(ConnectRoute), findsOneWidget);
      expect(sessions.session?.session.account.email, 'cyclist@example.com');
    });

    testWidgets('a used invite says so under the code', (tester) async {
      await openCreate(tester);
      await fill(tester, invite: 'USED-CODE');
      await tap(tester, 'Create account');

      expect(
        find.text(
          "This invite has expired or was already used. Ask the server's admin for a new one.",
        ),
        findsOneWidget,
      );
      expect(sessions.session, isNull);
    });

    testWidgets('a taken email says so under the email', (tester) async {
      await openCreate(tester);
      await fill(tester, email: 'runner@example.com');
      await tap(tester, 'Create account');
      expect(
        find.text(
          'An account already uses this email. Sign in instead, or use another email.',
        ),
        findsOneWidget,
      );
    });

    testWidgets('a short password is refused on the phone', (tester) async {
      await openCreate(tester);
      final before = server.requests.length;
      await fill(tester, password: 'short');
      await tap(tester, 'Create account');
      expect(find.text('Use at least 8 characters.'), findsOneWidget);
      expect(server.requests.length, before);
    });

    testWidgets('back goes to Sign in', (tester) async {
      await openCreate(tester);
      await tap(tester, 'Sign in');
      expect(find.byType(SignInScreen), findsOneWidget);
    });

    testWidgets('an empty server creates its admin without an invite', (
      tester,
    ) async {
      server.setupRequired = true;
      await pumpApp(tester);
      await chooseServer(tester);

      expect(find.byType(CreateAccountScreen), findsOneWidget);
      expect(find.text("You're the first one here"), findsOneWidget);
      expect(find.text('Invite code'), findsNothing);

      await tester.enterText(field('Name'), ' Alex ');
      await tester.enterText(field('Email'), 'admin@example.com');
      await tester.enterText(field('Password'), 'staple battery');
      await tap(tester, 'Create account');

      expect(find.byType(ConnectRoute), findsOneWidget);
      final register = server.requests.lastWhere(
        (r) => r.url.path.endsWith('/auth/register'),
      );
      expect(register.body, isNot(contains('invite_code')));
      expect(jsonDecode(register.body), containsPair('name', 'Alex'));
    });
  });
}
