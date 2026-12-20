// The notification inbox: how it words and groups the server's notifications, answers "which routine?" in place,
// marks notifications read, pages, and the bell on Today. Every notification, session and routine is invented.
import 'dart:async';
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart' as api;
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/notifications/inbox_data.dart';
import 'package:pulse/notifications/inbox_screen.dart';
import 'package:pulse/offline/write_queue.dart';
import 'package:pulse/settings/routes.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';

/// Saturday 19 December 2026, 9:00 local time.
final _now = DateTime(2026, 12, 19, 9);

api.Notification note(
  String id,
  DateTime at, {
  api.NotificationKind kind = api.NotificationKind.garmin,
  String title = 'Invented title',
  String body = 'Invented body',
  String? target,
  bool opened = false,
}) => api.Notification(
  id: id,
  kind: kind,
  title: title,
  body: body,
  target: target,
  createdAt: at.toUtc(),
  openedAt: opened ? at.toUtc() : null,
);

api.StrengthSession session(
  String id, {
  List<api.RoutineRef> suggestions = const [],
  api.StrengthSessionRoutine? routine,
}) => api.StrengthSession(
  id: id,
  localDate: '2026-12-19',
  startAt: DateTime.utc(2026, 12, 18, 18, 10),
  durationS: 3120,
  sources: const ['garmin'],
  routine: routine,
  suggestions: suggestions,
  estimated: true,
);

const _suggestions = [
  api.RoutineRef(id: 'r-legs', name: 'Legs A'),
  api.RoutineRef(id: 'r-push', name: 'Push A'),
];

class RecordingQueue implements WriteQueue {
  final writes = <(String, String, Object?)>[];

  @override
  Future<PendingWrite> enqueue(
    String method,
    String path, {
    Object? body,
  }) async {
    writes.add((method, path, body));
    return PendingWrite(
      id: 'w${writes.length}',
      accountId: 'a1',
      method: method,
      path: path,
      body: body,
      createdAt: _now.toUtc(),
    );
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// An invented server for the inbox: notifications newest first, paged by `before`, and strength sessions.
class FakeInboxTransport implements ApiTransport {
  FakeInboxTransport(this.notifications, {this.sessions = const []});

  List<api.Notification> notifications;
  List<api.StrengthSession> sessions;
  int pageSize = 50;
  bool offline = false;
  final opened = <String>[];
  final requests = <ApiRequest>[];

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    requests.add(request);
    if (offline) throw const NetworkException('connection');
    final path = request.path;
    if (request.method == 'GET' && path == '/api/v1/notifications') {
      final before = request.query['before'];
      final start = before == null ? 0 : int.parse(before);
      final limit = int.parse(request.query['limit'] ?? '50');
      final size = limit < pageSize ? limit : pageSize;
      final page = notifications.skip(start).take(size).toList();
      final next = start + size;
      return _json(
        api.NotificationList(
          notifications: page,
          nextBefore: next < notifications.length ? '$next' : null,
        ).toJson(),
      );
    }
    final open = RegExp(r'^/api/v1/notifications/([^/]+)/opened$')
        .firstMatch(path);
    if (request.method == 'POST' && open != null) {
      final id = Uri.decodeComponent(open.group(1)!);
      opened.add(id);
      final i = notifications.indexWhere((n) => n.id == id);
      final n = notifications[i];
      notifications[i] = api.Notification(
        id: n.id,
        kind: n.kind,
        title: n.title,
        body: n.body,
        target: n.target,
        createdAt: n.createdAt,
        openedAt: n.openedAt ?? _now.toUtc(),
      );
      return _json(notifications[i].toJson());
    }
    if (path == '/api/v1/strength-sessions') {
      return _json(api.StrengthSessionList(sessions: sessions).toJson());
    }
    return ApiResponse(404, jsonEncode({'code': 'not_found', 'message': ''}));
  }

  ApiResponse _json(Map<String, dynamic> body) =>
      ApiResponse(200, jsonEncode(body));
}

Future<GoRouter> pumpInbox(
  WidgetTester tester,
  FakeInboxTransport server, {
  RecordingQueue? queue,
}) async {
  tester.view
    ..physicalSize = const Size(390, 2400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final router = GoRouter(
    initialLocation: '/',
    routes: [
      GoRoute(
        path: '/',
        builder: (context, state) => const Scaffold(body: Text('Today')),
      ),
      GoRoute(
        path: InboxRoutes.inbox,
        builder: (context, state) => const InboxRoute(),
      ),
      GoRoute(
        path: '/connect',
        builder: (context, state) => const Scaffold(body: Text('Connect')),
      ),
      GoRoute(
        path: '/train/log',
        builder: (context, state) =>
            Scaffold(body: Text('Log ${state.uri.queryParameters['session']}')),
      ),
      GoRoute(
        path: SettingsRoutes.notifications,
        builder: (context, state) =>
            const Scaffold(body: Text('Notification settings')),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiProvider.overrideWithValue(api.PulseApi(server)),
        clockProvider.overrideWithValue(() => _now),
        jsonStoreProvider.overrideWithValue(MemoryJsonStore()),
        writeQueueProvider.overrideWithValue(queue ?? RecordingQueue()),
      ],
      child: MaterialApp.router(
        theme: pulseTheme(Brightness.dark),
        routerConfig: router,
      ),
    ),
  );
  unawaited(router.push(InboxRoutes.inbox));
  await tester.pumpAndSettle();
  return router;
}

void main() {
  group('wording', () {
    test('groups by day, newest first, with times, weekdays and dates', () {
      final view = inboxView(
        [
          note('a', DateTime(2026, 12, 19, 7, 5)),
          note('b', DateTime(2026, 12, 18, 20, 10), opened: true),
          note('c', DateTime(2026, 12, 14, 8)),
          note('d', DateTime(2026, 12, 2, 8)),
        ],
        _now,
        clock12h: true,
      );
      expect(
        [
          for (final g in view.groups)
            for (final e in g.entries) (g.title, e.id, e.time, e.unread),
        ],
        [
          ('Today', 'a', '7:05 am', true),
          ('Yesterday', 'b', '8:10 pm', false),
          ('Earlier', 'c', 'Mon', true),
          ('Earlier', 'd', '2 Dec', true),
        ],
      );
      expect(view.unread, isTrue);
      expect(
        inboxView([
          note('a', DateTime(2026, 12, 19, 7, 5)),
        ], _now).groups.single.entries.single.time,
        '07:05',
      );
    });

    test('each kind has its icon, and the server words the text', () {
      final view = inboxView([
        note(
          'r',
          DateTime(2026, 12, 19, 7),
          kind: api.NotificationKind.morningRecovery,
          title: 'Your recovery is ready',
          body: 'Invented recovery text.',
          target: '/recovery?date=2026-12-19',
        ),
        note('g', DateTime(2026, 12, 19, 6), target: '/connect'),
      ], _now);
      final entries = view.groups.single.entries;
      expect(
        [for (final e in entries) (e.icon, e.title, e.subtitle, e.target)],
        [
          (
            InboxIcon.recovery,
            'Your recovery is ready',
            'Invented recovery text.',
            '/recovery?date=2026-12-19',
          ),
          (InboxIcon.warning, 'Invented title', 'Invented body', '/connect'),
        ],
      );
    });

    test('"which routine?" offers the likeliest routines, then the pick', () {
      final asking = note(
        'w',
        DateTime(2026, 12, 19, 7),
        kind: api.NotificationKind.whichRoutine,
        title: 'Strength session 6:10–7:02 am',
        body: 'Which routine? Tap to pick it.',
        target: '/train/log?session=garmin%3A1001',
      );
      InboxEntry entry(
        Map<String, api.StrengthSession> sessions, [
        Map<String, String> picked = const {},
      ]) => inboxView(
        [asking],
        _now,
        sessions: sessions,
        picked: picked,
      ).groups.single.entries.single;

      final open = entry({
        'garmin:1001': session('garmin:1001', suggestions: _suggestions),
      });
      expect(open.title, 'Which routine?');
      expect(open.subtitle, 'Strength session 6:10–7:02 am');
      expect(open.sessionId, 'garmin:1001');
      expect(open.choices, const [
        InboxChoice('Legs A', routineId: 'r-legs'),
        InboxChoice('Push A', routineId: 'r-push'),
        InboxChoice('Other'),
      ]);
      expect(open.answered, isNull);

      final linked = entry({
        'garmin:1001': session(
          'garmin:1001',
          routine: const api.StrengthSessionRoutine(
            id: 'r-pull',
            name: 'Pull B',
            linkedBy: api.StrengthSessionRoutineLinkedBy.user,
          ),
        ),
      });
      expect(linked.choices, isEmpty);
      expect(linked.answered, 'Logged as Pull B');

      final picked = entry(
        {'garmin:1001': session('garmin:1001', suggestions: _suggestions)},
        {'garmin:1001': 'Legs A'},
      );
      expect(picked.choices, isEmpty);
      expect(picked.answered, 'Logged as Legs A');

      // The session unknown (the server couldn't say): a tap opens Log a routine instead.
      expect(entry(const {}).choices, isEmpty);
    });
  });

  group('screen', () {
    testWidgets('a tap marks the notification read and opens its target', (
      tester,
    ) async {
      final server = FakeInboxTransport([
        note(
          'g1',
          DateTime(2026, 12, 19, 8),
          title: 'Garmin key expired',
          target: '/connect',
        ),
        note(
          'g2',
          DateTime(2026, 12, 19, 7),
          title: 'Garmin sync keeps failing',
          opened: true,
        ),
      ]);
      await pumpInbox(tester, server);
      expect(find.text('Mark all read'), findsOneWidget);

      await tester.tap(find.text('Garmin key expired'));
      await tester.pumpAndSettle();
      expect(server.opened, ['g1']);
      expect(find.text('Connect'), findsOneWidget);
    });

    testWidgets('mark all read reads every unread one, once', (tester) async {
      final server = FakeInboxTransport([
        note('a', DateTime(2026, 12, 19, 8)),
        note('b', DateTime(2026, 12, 18, 8)),
        note('c', DateTime(2026, 12, 17, 8), opened: true),
      ]);
      await pumpInbox(tester, server);
      await tester.tap(find.text('Mark all read'));
      await tester.pumpAndSettle();
      expect(server.opened..sort(), ['a', 'b']);
      expect(find.text('Mark all read'), findsNothing);
    });

    testWidgets('read offline, it reads as read here all the same', (
      tester,
    ) async {
      final server = FakeInboxTransport([note('a', DateTime(2026, 12, 19, 8))]);
      await pumpInbox(tester, server);
      server.offline = true;
      await tester.tap(find.text('Mark all read'));
      await tester.pumpAndSettle();
      expect(find.text('Mark all read'), findsNothing);
    });

    testWidgets('"which routine?" answers in place through the write queue', (
      tester,
    ) async {
      final queue = RecordingQueue();
      final server = FakeInboxTransport(
        [
          note(
            'w',
            DateTime(2026, 12, 19, 7),
            kind: api.NotificationKind.whichRoutine,
            title: 'Strength session 6:10–7:02 am',
            target: '/train/log?session=garmin%3A1001',
          ),
        ],
        sessions: [session('garmin:1001', suggestions: _suggestions)],
      );
      await pumpInbox(tester, server, queue: queue);
      expect(find.text('Push A'), findsOneWidget);

      await tester.tap(find.text('Legs A'));
      await tester.pumpAndSettle();
      expect(queue.writes, hasLength(1));
      final (method, path, body) = queue.writes.single;
      expect(method, 'PUT');
      expect(path, '/api/v1/strength-sessions/garmin%3A1001/routine');
      expect((body! as Map)['routine_id'], 'r-legs');
      expect(find.text('Logged as Legs A'), findsOneWidget);
      expect(find.text('Push A'), findsNothing);
      expect(server.opened, ['w']);
      expect(find.text('Mark all read'), findsNothing);
    });

    testWidgets('"Other" opens Log a routine for the session', (tester) async {
      final server = FakeInboxTransport(
        [
          note(
            'w',
            DateTime(2026, 12, 19, 7),
            kind: api.NotificationKind.whichRoutine,
            target: '/train/log?session=garmin%3A1001',
          ),
        ],
        sessions: [session('garmin:1001', suggestions: _suggestions)],
      );
      await pumpInbox(tester, server);
      await tester.tap(find.text('Other'));
      await tester.pumpAndSettle();
      expect(find.text('Log garmin:1001'), findsOneWidget);
      expect(server.opened, ['w']);
    });

    testWidgets('empty, it offers the notification settings', (tester) async {
      await pumpInbox(tester, FakeInboxTransport([]));
      expect(find.text('Nothing here yet'), findsOneWidget);
      expect(find.text('Mark all read'), findsNothing);
      await tester.tap(find.text('Notification settings'));
      await tester.pumpAndSettle();
      expect(find.text('Notification settings'), findsOneWidget);
      expect(find.text('Nothing here yet'), findsNothing);
    });

    testWidgets('older pages load as the list nears its end', (tester) async {
      final server = FakeInboxTransport([
        for (var i = 0; i < 30; i++)
          note(
            'n$i',
            DateTime(2026, 12, 19, 8).subtract(Duration(hours: i * 5)),
            title: 'Invented $i',
            opened: true,
          ),
      ])..pageSize = 20;
      await pumpInbox(tester, server);
      expect(find.text('Invented 29', skipOffstage: false), findsNothing);
      await tester.drag(find.byType(CustomScrollView), const Offset(0, -2000));
      await tester.pumpAndSettle();
      expect(find.text('Invented 29', skipOffstage: false), findsOneWidget);
      expect(
        server.requests
            .where((r) => r.path == '/api/v1/notifications')
            .map((r) => r.query['before']),
        [null, '20'],
      );
    });

    testWidgets('offline, it says so and tries again', (tester) async {
      final server = FakeInboxTransport([note('a', DateTime(2026, 12, 19, 8))])
        ..offline = true;
      await pumpInbox(tester, server);
      expect(find.text("Couldn't load the inbox"), findsOneWidget);
      server.offline = false;
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(find.text('Invented title'), findsOneWidget);
    });
  });

  group('bell', () {
    test('unread while any of the newest is unopened', () async {
      final server = FakeInboxTransport([
        note('a', DateTime(2026, 12, 19, 8), opened: true),
      ]);
      ProviderContainer container() => ProviderContainer(
        overrides: [apiProvider.overrideWithValue(api.PulseApi(server))],
      );
      final read = container();
      addTearDown(read.dispose);
      expect(await read.read(inboxUnreadProvider.future), isFalse);

      server.notifications.add(note('b', DateTime(2026, 12, 18, 8)));
      final unread = container();
      addTearDown(unread.dispose);
      expect(await unread.read(inboxUnreadProvider.future), isTrue);

      server.offline = true;
      final offline = container();
      addTearDown(offline.dispose);
      expect(await offline.read(inboxUnreadProvider.future), isFalse);
    });
  });
}
