// Downloading the account export to a file, against an invented server.
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/notifications/server_notifications.dart';
import 'package:pulse/settings/export_screen.dart';
import 'package:pulse/storage/json_store.dart';

import '../support/fake_server.dart';

class _Notifier implements LocalNotifier {
  final shown = <({int id, String title, String payload})>[];

  @override
  Future<void> show({
    required int id,
    required String title,
    required String body,
    required String payload,
    List<NotificationAction> actions = const [],
  }) async => shown.add((id: id, title: title, payload: payload));

  @override
  bool get supportsActions => false;

  @override
  Stream<String> get taps => const Stream.empty();

  @override
  Future<String?> launchPayload() async => null;

  @override
  Future<bool> requestPermission() async => true;
}

void main() {
  late _Notifier notifier;
  late bool foreground;
  late TestClock clock;
  late FakePulseServer server;
  late ProviderContainer container;
  late Directory dir;

  setUp(() async {
    clock = TestClock();
    notifier = _Notifier();
    foreground = true;
    server = FakePulseServer(now: clock.call);
    dir = await Directory.systemTemp.createTemp('pulse-export-test');
    container = ProviderContainer(
      overrides: [
        httpClientProvider.overrideWithValue(server.client),
        sessionStoreProvider.overrideWithValue(MemorySessionStore()),
        jsonStoreProvider.overrideWithValue(MemoryJsonStore()),
        clockProvider.overrideWithValue(clock.call),
        deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
        localNotifierProvider.overrideWithValue(notifier),
        appInForegroundProvider.overrideWithValue(() => foreground),
        exportDirectoryProvider.overrideWithValue(
          Future.value(Directory('${dir.path}/export')),
        ),
      ],
    );
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  });

  tearDown(() async {
    container.dispose();
    await dir.delete(recursive: true);
  });

  ExportController export() => container.read(exportProvider.notifier);

  test('saves the zip to a file, reporting progress, and names it', () async {
    final zip = Uint8List.fromList(List.generate(200000, (i) => i % 251));
    server.route = (request, account) {
      if (request.url.path != '/api/v1/me/export') return null;
      return http.Response.bytes(
        zip,
        200,
        headers: {
          'content-type': 'application/zip',
          'content-disposition':
              'attachment; filename="pulse-export-2026-03-02.zip"',
        },
      );
    };
    final steps = <ExportState>[];
    container.listen(exportProvider, (_, next) => steps.add(next));

    await export().prepare();

    final state = container.read(exportProvider);
    expect(state.step, ExportStep.ready);
    final file = state.file!;
    expect(file.name, 'pulse-export-2026-03-02.zip');
    expect(file.bytes, zip.length);
    expect(await File(file.path).readAsBytes(), zip);
    expect(file.readyUntil, clock.value.add(ExportController.keepFor));
    expect(steps.first.step, ExportStep.preparing);
    expect(
      steps.where((s) => s.progress != null).map((s) => s.progress).last,
      1.0,
    );
    // Nothing partial is left behind.
    expect(
      Directory('${dir.path}/export')
          .listSync()
          .map((e) => e.uri.pathSegments.last),
      ['pulse-export-2026-03-02.zip'],
    );
  });

  test(
    'tells the user it is ready unless the export screen is in front of them',
    () async {
      server.route = (request, account) =>
          request.url.path == '/api/v1/me/export'
          ? http.Response.bytes([1, 2, 3], 200)
          : null;

      // Left the screen while it downloaded.
      await export().prepare();
      final n = notifier.shown.single;
      expect(n.title, 'Your export is ready');
      expect(n.id, ExportController.readyNotificationId);
      final payload = NotificationPayload.decode(n.payload)!;
      expect(payload.id, isNull);
      expect(payload.target, '/settings/export');

      // On the screen, in the foreground: it shows there.
      export().screenShown(true);
      await export().prepare();
      expect(notifier.shown, hasLength(1));

      // On the screen, with the app in the background.
      foreground = false;
      await export().prepare();
      expect(notifier.shown, hasLength(2));

      // A failed export says nothing.
      export().screenShown(false);
      server.route = (request, account) => http.Response('', 500);
      await export().prepare();
      expect(notifier.shown, hasLength(2));
    },
  );

  test('says why when the server refuses, and keeps nothing', () async {
    server.route = (request, account) => request.url.path == '/api/v1/me/export'
        ? http.Response(
            '{"code":"internal","message":"x","request_id":"r"}',
            500,
          )
        : null;

    await export().prepare();

    final state = container.read(exportProvider);
    expect(state.step, ExportStep.idle);
    expect(state.error, isNotNull);
    final saved = Directory('${dir.path}/export');
    expect(saved.existsSync() ? saved.listSync() : const [], isEmpty);
  });

  test('finds a kept export, and deletes one older than a week', () async {
    final folder = Directory('${dir.path}/export')..createSync(recursive: true);
    final kept = File('${folder.path}/pulse-export-2026-03-01.zip')
      ..writeAsBytesSync([1, 2, 3]);
    kept.setLastModifiedSync(clock.value.subtract(const Duration(days: 1)));

    await export().restore();
    expect(container.read(exportProvider).step, ExportStep.ready);
    expect(container.read(exportProvider).file!.bytes, 3);

    clock.advance(const Duration(days: 7));
    await export().restore();
    expect(container.read(exportProvider).step, ExportStep.idle);
    expect(kept.existsSync(), isFalse);
  });

  test('names a file from the date when the server gives no name', () {
    expect(
      exportFileName(null, DateTime.utc(2026, 12, 18, 23)),
      'pulse-export-2026-12-18.zip',
    );
    expect(
      exportFileName('attachment; filename="../evil.zip"', DateTime.utc(2026)),
      'pulse-export-2026-01-01.zip',
    );
    expect(formatBytes(412 * 1000 * 1000), '412 MB');
    expect(formatBytes(3400000), '3.4 MB');
  });
}
