// The account page against an invented server: the name, changing the name and the email, and changing the password.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/account_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/widgets/pulse_controls.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;
  late ProviderContainer container;

  setUp(() async {
    clock = TestClock();
    server = FakePulseServer(now: clock.call)..names['acct-1'] = 'Alex';
    sessions = MemorySessionStore();
    container = testContainer(server: server, clock: clock, sessions: sessions);
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  });
  tearDown(() => container.dispose());

  /// Lets the requests finish: the session store and its lock wait on real I/O, outside the test's fake time. Until
  /// then a busy button's spinner turns, so the frames are pumped one by one before settling.
  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 5; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.pumpAndSettle();
  }

  Future<void> pump(WidgetTester tester) async {
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          theme: pulseTheme(Brightness.dark),
          home: const AccountRoute(),
        ),
      ),
    );
    await settle(tester);
  }

  Finder field(String label) => find.descendant(
    of: find.widgetWithText(PulseTextField, label),
    matching: find.byType(TextField),
  );

  Map<String, dynamic> lastBody(String method, String path) => jsonDecode(
    server.requests
        .lastWhere((r) => r.method == method && r.url.path == path)
        .body,
  ) as Map<String, dynamic>;

  testWidgets("shows the account's name and email", (tester) async {
    await pump(tester);
    expect(find.text('Alex'), findsOneWidget);
    expect(find.text('runner@example.com'), findsOneWidget);
  });

  testWidgets('changes the name in place and keeps it in the session', (
    tester,
  ) async {
    await pump(tester);
    await tester.tap(find.text('Name'));
    await tester.pumpAndSettle();
    expect(find.text('Change name'), findsOneWidget);
    await tester.enterText(field('Name'), '  Sam Example ');
    await tester.tap(find.text('Save'));
    await settle(tester);

    expect(lastBody('PUT', '/api/v1/me'), {
      'email': 'runner@example.com',
      'name': 'Sam Example',
    });
    expect(find.text('Change name'), findsNothing);
    expect(find.text('Sam Example'), findsOneWidget);
    expect(sessions.session!.session.account.name, 'Sam Example');
  });

  testWidgets('a blank name removes it', (tester) async {
    await pump(tester);
    await tester.tap(find.text('Name'));
    await tester.pumpAndSettle();
    await tester.enterText(field('Name'), '   ');
    await tester.tap(find.text('Save'));
    await settle(tester);
    expect(lastBody('PUT', '/api/v1/me'), {'email': 'runner@example.com'});
    expect(find.text('Alex'), findsNothing);
    expect(sessions.session!.session.account.name, isNull);
  });

  testWidgets('changes the email, and says when another account has it', (
    tester,
  ) async {
    await pump(tester);
    await tester.tap(find.text('Email'));
    await tester.pumpAndSettle();
    expect(find.text('Change email'), findsOneWidget);
    await tester.enterText(field('Email'), 'swimmer@example.com');
    await tester.tap(find.text('Save'));
    await settle(tester);
    expect(
      find.text('Another account already uses this email.'),
      findsOneWidget,
    );

    await tester.enterText(field('Email'), 'new@example.com');
    await tester.tap(find.text('Save'));
    await settle(tester);
    expect(lastBody('PUT', '/api/v1/me'), {
      'email': 'new@example.com',
      'name': 'Alex',
    });
    expect(find.text('new@example.com'), findsOneWidget);
    expect(sessions.session!.session.account.email, 'new@example.com');
  });

  testWidgets('cancel leaves the profile as it was', (tester) async {
    await pump(tester);
    await tester.tap(find.text('Name'));
    await tester.pumpAndSettle();
    await tester.enterText(field('Name'), 'Someone else');
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('Alex'), findsOneWidget);
    expect(server.requests.where((r) => r.method == 'PUT'), isEmpty);
  });

  testWidgets('changes the password with the current one, and says when', (
    tester,
  ) async {
    await pump(tester);
    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    final current = find.byType(TextField).first;
    final next = find.descendant(
      of: find.byType(PulseTextField),
      matching: find.byType(TextField),
    );

    // Wrong current password: said under it, and this phone stays signed in.
    await tester.enterText(current, 'not it');
    await tester.enterText(next, 'a new passphrase');
    await tester.tap(find.text('Save password'));
    await settle(tester);
    expect(find.text('This password is wrong.'), findsOneWidget);
    expect(container.read(authProvider).value!.signedIn, isTrue);

    // Too short: refused before asking the server.
    final sent = server.requests.length;
    await tester.enterText(current, 'correct horse');
    await tester.enterText(next, 'short');
    await tester.tap(find.text('Save password'));
    await tester.pumpAndSettle();
    expect(find.text('Use at least 8 characters.'), findsOneWidget);
    expect(server.requests.length, sent);

    await tester.enterText(next, 'a new passphrase');
    await tester.tap(find.text('Save password'));
    await settle(tester);
    expect(lastBody('POST', '/api/v1/me/password'), {
      'current_password': 'correct horse',
      'new_password': 'a new passphrase',
    });
    expect(find.text('Change password'), findsNothing);
    expect(find.text('Changed ${dayMonth(clock())}'), findsOneWidget);
    expect(server.accounts['runner@example.com']!.$2, 'a new passphrase');
    expect(container.read(authProvider).value!.signedIn, isTrue);
  });
}
