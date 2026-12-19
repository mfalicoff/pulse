// Signing devices out from Settings: devices, against an invented server.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/devices_screen.dart';
import 'package:pulse/settings/settings_ui.dart';
import 'package:pulse/theme/pulse_theme.dart';

import '../support/fake_server.dart';

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late ProviderContainer container;
  late Set<String> revoked;

  Map<String, Object> device(String id, String name, Duration ago) => {
    'id': id,
    'name': name,
    'created_at': '2026-01-05T08:00:00Z',
    'last_used_at': clock().subtract(ago).toUtc().toIso8601String(),
    'current': id == 'phone',
  };

  setUp(() async {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    revoked = {};
    server.route = (request, account) {
      final path = request.url.path;
      if (request.method == 'GET' && path == '/api/v1/devices') {
        final all = [
          device('phone', 'Pixel 9', Duration.zero),
          device('tablet', 'iPad Air', const Duration(days: 3)),
          device('old', 'Galaxy S21', const Duration(days: 42)),
        ];
        return http.Response(
          jsonEncode({
            'devices': [
              for (final d in all)
                if (!revoked.contains(d['id'])) d,
            ],
          }),
          200,
          headers: {'content-type': 'application/json'},
        );
      }
      return null;
    };
    container = testContainer(server: server, clock: clock);
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  });
  tearDown(() => container.dispose());

  /// The DELETE requests sent, by device id; the fake server marks its own devices only, so the list follows them.
  List<String> deletes() => [
    for (final r in server.requests)
      if (r.method == 'DELETE') r.url.pathSegments.last,
  ];

  /// Lets the requests finish: the session store and its lock wait on real I/O, outside the test's fake time.
  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 5; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pumpAndSettle();
    }
  }

  Future<void> pump(WidgetTester tester) async {
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          theme: pulseTheme(Brightness.dark),
          home: const DevicesRoute(),
        ),
      ),
    );
    await settle(tester);
  }

  testWidgets('lists the devices, with when each was last used', (
    tester,
  ) async {
    await pump(tester);
    expect(find.text('This phone'), findsOneWidget);
    expect(find.text('active now'), findsOneWidget);
    expect(find.text('active 3 days ago'), findsOneWidget);
    expect(find.text('active 6 weeks ago'), findsOneWidget);
  });

  testWidgets('signs one device out and says so', (tester) async {
    await pump(tester);
    final before = server.requests.length;
    revoked.add('tablet');
    await tester.tap(
      find.byWidgetPredicate(
        (w) => w is SettingsRowAction && w.semanticLabel == 'Sign out iPad Air',
      ),
    );
    await settle(tester);
    expect(deletes(), ['tablet']);
    expect(server.requests.length, greaterThan(before));
    expect(find.text('iPad Air signed out'), findsOneWidget);
    expect(find.text('iPad Air'), findsNothing);
  });

  testWidgets('signs every other device out, never this phone', (tester) async {
    await pump(tester);
    revoked.addAll({'tablet', 'old'});
    await tester.tap(find.text('Sign out all other devices'));
    await settle(tester);
    expect(deletes(), unorderedEquals(['tablet', 'old']));
    expect(find.text('2 devices signed out'), findsOneWidget);
    expect(find.text('Pixel 9'), findsOneWidget);
  });
}
