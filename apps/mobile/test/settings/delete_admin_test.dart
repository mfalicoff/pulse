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
    late bool revoked;
    late bool created;

    Map<String, Object?> job(String kind, Map<String, Object?> fields) => {
      'kind': kind,
      'next_run_at': '2026-03-02T07:00:00Z',
      'running': false,
      ...fields,
    };

    setUp(() {
      revoked = false;
      created = false;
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
        ('GET', '/api/v1/admin/users') => _json(200, {
          'users': [
            {
              'id': 'u-1',
              'email': 'alex@example.com',
              'is_admin': true,
              'created_at': '2026-01-01T12:00:00Z',
              'jobs': [
                job('garmin_sync', {
                  'last_status': 'ok',
                  'last_success_at': '2026-03-02T06:09:00Z',
                }),
              ],
            },
            {
              'id': 'u-2',
              'email': 'sam@example.com',
              'is_admin': false,
              'created_at': '2026-01-02T12:00:00Z',
              'jobs': [
                job('garmin_sync', {
                  'last_status': 'failed',
                  'last_error': 'key_expired',
                  'last_success_at': '2026-02-27T12:00:00Z',
                  'failing_since': '2026-02-28T06:15:00Z',
                }),
              ],
            },
            {
              'id': 'u-3',
              'email': 'robin@example.com',
              'is_admin': false,
              'created_at': '2026-01-03T12:00:00Z',
              'jobs': <Object>[],
            },
          ],
        }),
        ('GET', '/api/v1/admin/invites') => _json(200, {
          'invites': [
            if (created)
              {
                'id': 'inv-3',
                'created_at': '2026-03-02T06:15:00Z',
                'expires_at': '2026-03-09T06:15:00Z',
              },
            if (!revoked)
              {
                'id': 'inv-2',
                'created_at': '2026-02-28T12:00:00Z',
                'expires_at': '2026-03-07T12:00:00Z',
              },
            {
              'id': 'inv-1',
              'created_at': '2026-02-10T12:00:00Z',
              'expires_at': '2026-02-17T12:00:00Z',
              'used_at': '2026-02-12T12:00:00Z',
              'used_by': {'id': 'u-3', 'email': 'robin@example.com'},
            },
            {
              'id': 'inv-0',
              'created_at': '2026-01-10T12:00:00Z',
              'expires_at': '2026-01-17T12:00:00Z',
            },
          ],
        }),
        ('GET', '/api/v1/admin/planner') => _json(200, {
          'reachable': true,
          'checked_at': '2026-03-02T06:15:00Z',
        }),
        ('DELETE', '/api/v1/admin/invites/inv-2') => () {
          revoked = true;
          return http.Response('', 204);
        }(),
        ('POST', '/api/v1/admin/invites') => () {
          created = true;
          return _json(201, {
            'id': 'inv-3',
            'code': 'P3WN-6HTA-K7QD-82MX',
            'created_at': '2026-03-02T06:15:00Z',
            'expires_at': '2026-03-09T06:15:00Z',
          });
        }(),
        _ => null,
      };
    });

    testWidgets('shows job health, the planner, the users and the invites', (
      tester,
    ) async {
      await pump(tester, const AdminRoute());

      expect(find.text('Garmin sync'), findsOneWidget);
      expect(find.text('2 of 3 ok'), findsOneWidget);
      expect(find.text('All ok'), findsOneWidget);
      expect(find.text('Planner'), findsOneWidget);
      expect(find.text('Reachable'), findsOneWidget);

      expect(find.text('USERS · 3'), findsOneWidget);
      expect(find.text('alex@example.com'), findsOneWidget);
      expect(find.text('Admin'), findsOneWidget);
      expect(find.text('Last sync 6 min ago'), findsOneWidget);
      expect(
        find.text('Garmin sync failing for 2 days · key expired'),
        findsOneWidget,
      );
      expect(find.text('No Garmin sync yet'), findsOneWidget);

      expect(find.text('Open invite'), findsOneWidget);
      expect(find.text('Created 28 Feb · expires 7 Mar'), findsOneWidget);
      expect(find.text('Used invite'), findsOneWidget);
      expect(find.text('Used by robin@example.com on 12 Feb'), findsOneWidget);
      expect(find.text('Expired invite'), findsOneWidget);
      expect(find.text('Created 10 Jan · expired 17 Jan'), findsOneWidget);
      // Only the open invite can be revoked.
      expect(find.text('Revoke'), findsOneWidget);
    });

    testWidgets('Revoke revokes the open invite and reads the list again', (
      tester,
    ) async {
      await pump(tester, const AdminRoute());

      await tester.drag(find.byType(CustomScrollView), const Offset(0, -600));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Revoke'));
      await tester.pumpAndSettle();

      expect(
        server.requests.where(
          (r) =>
              r.method == 'DELETE' &&
              r.url.path == '/api/v1/admin/invites/inv-2',
        ),
        hasLength(1),
      );
      expect(find.text('Open invite'), findsNothing);
      expect(find.text('Revoke'), findsNothing);
      expect(find.text('Used invite'), findsOneWidget);
    });

    testWidgets('a server without the lists still shows the jobs', (
      tester,
    ) async {
      final full = server.route;
      server.route = (request, account) {
        final path = request.url.path;
        if (request.method == 'GET' &&
            path != '/api/v1/admin/jobs' &&
            path.startsWith('/api/v1/admin/')) {
          return _error(404, 'not_found');
        }
        return full!(request, account);
      };
      await pump(tester, const AdminRoute());

      expect(find.text('Garmin sync'), findsOneWidget);
      expect(find.text('Planner'), findsNothing);
      expect(find.text('USERS · 3'), findsNothing);
      expect(find.text('Create invite'), findsOneWidget);
    });

    testWidgets('creates an invite to copy, shown once above the list', (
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

      await tester.drag(find.byType(CustomScrollView), const Offset(0, -600));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Create invite'));
      await tester.pumpAndSettle();

      expect(find.text('New invite'), findsOneWidget);
      expect(find.text('P3WN-6HTA-K7QD-82MX'), findsOneWidget);
      expect(find.text('Create invite'), findsNothing);
      // The list is read again, but the new invite isn't listed twice.
      expect(
        server.requests.where((r) => r.url.path == '/api/v1/admin/invites'),
        hasLength(3),
      );
      expect(find.text('Open invite'), findsOneWidget);

      await tester.drag(find.byType(CustomScrollView), const Offset(0, -600));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(copied, 'P3WN-6HTA-K7QD-82MX');
    });
  });

  test('a user\'s sync reads its garmin_sync job', () {
    final now = DateTime.utc(2026, 3, 2, 12);
    JobStatus sync({
      JobRunStatus? status,
      String? error,
      DateTime? success,
      DateTime? failing,
    }) => JobStatus(
      kind: 'garmin_sync',
      nextRunAt: now,
      running: false,
      lastStatus: status,
      lastError: error,
      lastSuccessAt: success,
      failingSince: failing,
    );
    expect(AdminUserRow.syncStatus(null, now), ('No Garmin sync yet', false));
    expect(AdminUserRow.syncStatus(sync(status: JobRunStatus.skipped), now), (
      'No Garmin sync yet',
      false,
    ));
    expect(
      AdminUserRow.syncStatus(
        sync(
          status: JobRunStatus.ok,
          success: now.subtract(const Duration(hours: 3)),
        ),
        now,
      ),
      ('Last sync 3 hours ago', false),
    );
    expect(
      AdminUserRow.syncStatus(
        sync(
          status: JobRunStatus.failed,
          error: 'timed_out',
          failing: now.subtract(const Duration(hours: 5)),
        ),
        now,
      ),
      ('Garmin sync failing for 5 hours · timed out', true),
    );
    expect(
      AdminUserRow.syncStatus(
        sync(status: JobRunStatus.failed, failing: now),
        now,
      ),
      ('Garmin sync failing', true),
    );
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
