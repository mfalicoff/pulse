// Deleting the account and creating an invite, against an invented server.
import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/admin_screen.dart';
import 'package:pulse/settings/delete_screen.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';

import '../support/fake_server.dart';

http.Response _json(int status, Object body) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json', 'x-request-id': 'req-test'},
);

http.Response _error(int status, String code) =>
    _json(status, {'code': code, 'message': 'Refused.', 'request_id': 'r'});

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemorySessionStore sessions;

  setUp(() {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    sessions = MemorySessionStore();
  });

  Future<ProviderContainer> pump(WidgetTester tester, Widget screen) async {
    tester.view
      ..physicalSize = const Size(390, 1260)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final container = testContainer(
      server: server,
      clock: clock,
      sessions: sessions,
      store: MemoryJsonStore(),
    );
    addTearDown(container.dispose);
    await container.read(authProvider.future);
    await container
        .read(authProvider.notifier)
        .chooseServer('pulse.example.com');
    await container
        .read(authProvider.notifier)
        .signIn(email: 'runner@example.com', password: 'correct horse');
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(theme: pulseTheme(Brightness.dark), home: screen),
      ),
    );
    await tester.pumpAndSettle();
    return container;
  }

  Future<void> deleteWith(WidgetTester tester, String password) async {
    await tester.enterText(find.byType(TextField), password);
    await tester.tap(find.text('Delete my account'));
    // The button spins while it signs out, so the frames never settle: pump them for a while instead.
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  group('delete account', () {
    setUp(() {
      server.route = (request, account) {
        if (request.url.path != '/api/v1/me/delete') return null;
        final body = jsonDecode(request.body) as Map<String, dynamic>;
        if (body['password'] != 'correct horse') {
          return _error(403, 'invalid_credentials');
        }
        return http.Response('', 204);
      };
    });

    testWidgets('a wrong password says so and keeps the phone signed in', (
      tester,
    ) async {
      await pump(tester, const DeleteAccountRoute());
      expect(find.textContaining("You're the server's admin"), findsOneWidget);

      await deleteWith(tester, 'wrong');

      expect(find.text("That password isn't right."), findsOneWidget);
      expect(sessions.session, isNotNull);

      // Typing again clears the message.
      await tester.enterText(find.byType(TextField), 'wrong again');
      await tester.pump();
      expect(find.text("That password isn't right."), findsNothing);
    });

    testWidgets('the right password deletes the account and signs out', (
      tester,
    ) async {
      final container = await pump(tester, const DeleteAccountRoute());

      await deleteWith(tester, 'correct horse');

      expect(
        server.requests.where((r) => r.url.path == '/api/v1/me/delete'),
        hasLength(1),
      );
      expect(sessions.session, isNull);
      expect(container.read(authProvider).value?.signedIn, isFalse);
    });

    testWidgets('the admin with members is told why', (tester) async {
      server.route = (request, account) =>
          request.url.path == '/api/v1/me/delete'
          ? _error(409, 'admin_has_members')
          : null;
      await pump(tester, const DeleteAccountRoute());

      await deleteWith(tester, 'correct horse');

      expect(find.textContaining('Other accounts are still'), findsOneWidget);
      expect(sessions.session, isNotNull);
    });
  });

  group('admin', () {
    setUp(() {
      server.route = (request, account) => switch ((
        request.method,
        request.url.path,
      )) {
        ('GET', '/api/v1/admin/jobs') => _json(200, {
          'kinds': [
            {'kind': 'garmin_sync', 'users': 3, 'failing': 1, 'running': 0},
            {'kind': 'score_refresh', 'users': 3, 'failing': 0, 'running': 0},
          ],
          'users': <Object>[],
        }),
        ('POST', '/api/v1/admin/invites') => _json(201, {
          'id': 'inv-1',
          'code': 'P3WN-6HTA-K7QD-82MX',
          'created_at': '2026-03-02T06:15:00Z',
          'expires_at': '2026-03-09T06:15:00Z',
        }),
        _ => null,
      };
    });

    testWidgets('shows job health and creates an invite to copy', (
      tester,
    ) async {
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied = (call.arguments as Map)['text'] as String;
          }
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await pump(tester, const AdminRoute());

      expect(find.text('Garmin sync'), findsOneWidget);
      expect(find.text('2 of 3 ok'), findsOneWidget);
      expect(find.text('All ok'), findsOneWidget);
      // No users or invites endpoint yet: those sections are left out.
      expect(find.text('USERS · 3'), findsNothing);

      await tester.tap(find.text('Create invite'));
      await tester.pumpAndSettle();

      expect(find.text('New invite'), findsOneWidget);
      expect(find.text('P3WN-6HTA-K7QD-82MX'), findsOneWidget);
      expect(find.text('Create invite'), findsNothing);

      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(copied, 'P3WN-6HTA-K7QD-82MX');
    });
  });

  test('job rows read the job health', () {
    final row = AdminJobRow.fromHealth(
      const JobHealth(kind: 'weekly_send', users: 2, failing: 0, running: 0),
    );
    expect(row.title, 'Weekly send');
    expect(row.subtitle, isNull);
    expect(row.value, 'All ok');
    expect(row.ok, isTrue);
  });
}
