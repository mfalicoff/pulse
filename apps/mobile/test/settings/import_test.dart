// Importing a MacroFactor export or a Workout Log CSV, against an invented server with invented files.
import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/import_screen.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/time_zone.dart';

import '../support/fake_server.dart';
import '../support/time_zone.dart';

const _path = '/api/v1/imports/macrofactor';

Map<String, Object> _import({String last = '2026-02-14', int workouts = 31}) =>
    {
      'source': 'macrofactor',
      'imported_at': '2026-02-14T18:00:00Z',
      'time_zone': 'America/Toronto',
      'first': '2026-01-01',
      'last': last,
      'workouts': workouts,
      'days': 45,
      'skipped': 2,
      'summary': 'Last import Feb 14: Jan 1 – Feb 14, $workouts workouts',
    };

/// A JSON response in UTF-8, as the server sends it (the summaries hold an en dash).
http.Response _json(Object body, int status) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json; charset=utf-8'},
);

ImportFile _file(Uint8List bytes, {String name = 'export.xlsx'}) =>
    ImportFile(name: name, bytes: bytes.length, read: () async => bytes);

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late ProviderContainer container;
  late List<ImportFile?> picks;

  setUp(() async {
    clock = TestClock();
    server = FakePulseServer(now: clock.call);
    picks = [];
    container = ProviderContainer(
      overrides: [
        httpClientProvider.overrideWithValue(server.client),
        sessionStoreProvider.overrideWithValue(MemorySessionStore()),
        jsonStoreProvider.overrideWithValue(MemoryJsonStore()),
        clockProvider.overrideWithValue(clock.call),
        deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
        timeZoneProvider.overrideWithValue(
          const FixedTimeZone('America/Toronto'),
        ),
        importFilePickerProvider.overrideWithValue(
          () async => picks.removeAt(0),
        ),
      ],
    );
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  });

  tearDown(() => container.dispose());

  ImportController controller() => container.read(importProvider.notifier);

  List<http.Request> imports() => server.requests
      .where((r) => r.url.path == _path && r.method == 'POST')
      .toList();

  test(
    'sends the file in base64 with the time zone, reporting progress',
    () async {
      final bytes = Uint8List.fromList(List.generate(200001, (i) => i % 251));
      server.route = (request, account) =>
          request.url.path == _path && request.method == 'POST'
          ? _json(_import(), 200)
          : null;
      final steps = <ImportState>[];
      container.listen(importProvider, (_, next) => steps.add(next));

      await controller().import(_file(bytes));

      final sent = imports().single;
      expect(sent.headers['content-type'], startsWith('application/json'));
      final body = jsonDecode(sent.body) as Map<String, dynamic>;
      expect(body.keys, unorderedEquals(['time_zone', 'file_base64']));
      expect(body['time_zone'], 'America/Toronto');
      expect(base64Decode(body['file_base64'] as String), bytes);
      expect(sent.contentLength, utf8.encode(sent.body).length);

      final state = container.read(importProvider);
      expect(state.step, ImportStep.imported);
      expect(state.result!.workouts, 31);
      expect(state.last!.last, '2026-02-14');
      expect(steps.first.step, ImportStep.importing);
      final progress = steps
          .where((s) => s.step == ImportStep.importing)
          .map((s) => s.progress!)
          .toList();
      expect(progress.length, greaterThan(3));
      expect(progress, orderedEquals([...progress]..sort()));
      expect(progress.last, 1.0);
    },
  );

  test('shows the server\'s message for a file it rejects, keeping the last '
      'import', () async {
    server.route = (request, account) {
      if (request.url.path != _path) return null;
      if (request.method == 'GET') {
        return _json({'last_import': _import()}, 200);
      }
      return http.Response(
        jsonEncode({
          'code': 'import_rejected',
          'message': "This isn't a MacroFactor export: it has no Quick Export or Workout Log sheet.",
          'request_id': 'req-1',
          'fields': [
            {'field': 'file_base64', 'message': 'not_a_macrofactor_export'},
          ],
        }),
        422,
      );
    };
    await controller().load();
    picks.add(_file(Uint8List.fromList([1, 2, 3]), name: 'budget.xlsx'));

    await controller().choose();

    final state = container.read(importProvider);
    expect(state.step, ImportStep.rejected);
    expect(
      state.rejection,
      "This isn't a MacroFactor export: it has no Quick Export or Workout Log sheet.",
    );
    expect(state.file!.name, 'budget.xlsx');
    expect(state.last!.workouts, 31);
    expect(state.error, isNull);
  });

  test('refuses a file over 50 MB without sending it', () async {
    await controller().import(
      ImportFile(
        name: 'huge.xlsx',
        bytes: maxImportBytes + 1,
        read: () => throw StateError('read'),
      ),
    );

    final state = container.read(importProvider);
    expect(state.step, ImportStep.rejected);
    expect(state.rejection, 'The file is larger than 50 MB.');
    expect(imports(), isEmpty);
  });

  test('shows the server\'s words for a file too large', () async {
    server.route = (request, account) => request.url.path == _path
        ? http.Response(
            jsonEncode({
              'code': 'file_too_large',
              'message': 'The file is larger than 50 MB.',
              'request_id': 'req-2',
            }),
            413,
          )
        : null;

    await controller().import(_file(Uint8List.fromList([1])));

    expect(
      container.read(importProvider).rejection,
      'The file is larger than 50 MB.',
    );
  });

  test('renews an expired access token and sends the file again', () async {
    server.route = (request, account) =>
        request.url.path == _path && request.method == 'POST'
        ? _json(_import(), 200)
        : null;
    // The server expired the token before the phone thought it would.
    server.expireAccessTokens();

    await controller().import(_file(Uint8List.fromList([7, 8, 9])));

    expect(container.read(importProvider).step, ImportStep.imported);
    expect(imports(), hasLength(2));
    expect(
      base64Decode(
        (jsonDecode(imports().last.body) as Map)['file_base64'] as String,
      ),
      [7, 8, 9],
    );
  });

  test('says why when the server can\'t be reached', () async {
    server.offline = true;

    await controller().import(_file(Uint8List.fromList([1, 2])));

    final state = container.read(importProvider);
    expect(state.step, ImportStep.idle);
    expect(state.error, contains("couldn't reach the server"));
  });

  test('a cancelled pick changes nothing', () async {
    picks.add(null);

    await controller().choose();

    expect(container.read(importProvider).step, ImportStep.idle);
    expect(imports(), isEmpty);
  });

  test('reads the last import, and none before the first', () async {
    server.route = (request, account) =>
        request.url.path == _path && request.method == 'GET'
        ? _json(<String, Object>{}, 200)
        : null;
    await controller().load();
    expect(container.read(importProvider).last, isNull);

    server.route = (request, account) =>
        request.url.path == _path && request.method == 'GET'
        ? _json({'last_import': _import(workouts: 1)}, 200)
        : null;
    await controller().load();
    expect(container.read(importProvider).last!.workouts, 1);
  });

  testWidgets('the screen shows the last import, then what a new one stored', (
    tester,
  ) async {
    server.route = (request, account) {
      if (request.url.path != _path) return null;
      return request.method == 'GET'
          ? _json({'last_import': _import(last: '2026-02-14')}, 200)
          : _json(_import(last: '2026-03-01', workouts: 40), 200);
    };
    Future<void> settle() async {
      for (var i = 0; i < 5; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pumpAndSettle();
      }
    }

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          theme: pulseTheme(Brightness.dark),
          home: const ImportRoute(),
        ),
      ),
    );
    await settle();
    expect(find.text('EITHER FILE'), findsOneWidget);
    expect(find.text('LAST IMPORT'), findsOneWidget);
    expect(find.text('Jan 1 – Feb 14 · 31 workouts'), findsOneWidget);

    picks.add(_file(Uint8List.fromList([1, 2, 3])));
    // The foot button sits under the content: scroll to it (ensureVisible doesn't reach it).
    await tester.drag(find.byType(CustomScrollView), const Offset(0, -600));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Choose a file'));
    await settle();

    expect(find.text('Imported'), findsOneWidget);
    expect(find.text('Jan 1 – Mar 1'), findsOneWidget);
    expect(find.text('40'), findsOneWidget);
    expect(find.text('See your workouts'), findsOneWidget);
    expect(find.text('Import another file'), findsOneWidget);
    expect(find.text('LAST IMPORT'), findsNothing);
  });

  test('base64 chunks join into the file\'s base64', () {
    for (final n in [0, 1, 2, 3, 4, 47, 48, 49, 100]) {
      final bytes = Uint8List.fromList(List.generate(n, (i) => i * 7));
      final joined = base64Chunks(bytes, chunk: 12).map(ascii.decode).join();
      expect(joined, base64Encode(bytes), reason: '$n bytes');
      expect(base64EncodedLength(n), joined.length);
    }
  });

  test('words the dates and skipped values', () {
    expect(formatMonthDay(DateTime(2026, 3, 2)), 'Mar 2');
    MacroFactorImport range(String first, String last) =>
        MacroFactorImport.fromJson({
          ..._import(),
          'first': first,
          'last': last,
        });
    expect(importRange(range('2026-03-02', '2026-12-18')), 'Mar 2 – Dec 18');
    expect(importRange(range('2026-03-02', '2026-03-02')), 'Mar 2');
    expect(
      importRange(range('2025-12-30', '2026-01-04')),
      'Dec 30, 2025 – Jan 4, 2026',
    );
    expect(skippedSentence(0), isNull);
    expect(
      skippedSentence(1),
      startsWith('1 value skipped: no one could have it'),
    );
    expect(skippedSentence(3), startsWith('3 values skipped'));
  });
}
