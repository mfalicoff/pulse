// "Which routine?" raised on the phone after the upload sends a new workout, and its actions. Every workout, routine,
// session and account is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:pulse/api/api_client.dart' show HealthSource;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/health/health_sync.dart';
import 'package:pulse/notifications/routine_prompts.dart';
import 'package:pulse/notifications/server_notifications.dart';
import 'package:pulse/settings/preferences.dart';
import 'package:pulse/storage/isolate_lock.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/time_zone.dart';
import 'package:pulse_health/pulse_health.dart';

import '../support/fake_server.dart';
import '../support/time_zone.dart';

/// The phone's (invented) time zone, which a pick is sent with.
const _zone = 'Europe/Paris';

typedef Shown = ({
  int id,
  String title,
  String body,
  String payload,
  List<NotificationAction> actions,
});

class _Notifier implements LocalNotifier {
  final shown = <Shown>[];
  bool actions = true;

  @override
  Future<void> show({
    required int id,
    required String title,
    required String body,
    required String payload,
    List<NotificationAction> actions = const [],
  }) async => shown.add((
    id: id,
    title: title,
    body: body,
    payload: payload,
    actions: actions,
  ));

  @override
  bool get supportsActions => actions;

  @override
  Stream<String> get taps => const Stream.empty();

  @override
  Future<String?> launchPayload() async => null;

  @override
  Future<bool> requestPermission() async => true;
}

class _OpenLock implements IsolateLock {
  @override
  Future<T> run<T>(Future<T> Function() body, {Duration? timeout}) => body();

  @override
  Future<T?> tryRun<T>(Future<T> Function() body) => body();
}

http.Response json(int status, Object? body) => http.Response(
  jsonEncode(body),
  status,
  headers: {'content-type': 'application/json'},
);

/// An invented workout from the phone's health store, at UTC-5.
Map<String, dynamic> workout(
  String id, {
  String start = '2026-03-02T23:10:00Z',
  String end = '2026-03-03T00:02:00Z',
  String type = 'strength_training',
  String? title,
}) => {
  'record_id': id,
  'kind': 'workout',
  'start': start,
  'end': end,
  'utc_offset_min': -300,
  'origin': 'com.example.workouts',
  'workout': {'activity_type': type, 'title': ?title},
};

/// An invented strength session as the server lists it.
Map<String, Object?> session(
  String id, {
  String start = '2026-03-02T23:10:00Z',
  double duration = 3120,
  Map<String, Object?>? routine,
  List<Map<String, Object?>> suggestions = const [
    {'id': 'r-a', 'name': 'Upper A'},
    {'id': 'r-b', 'name': 'Lower B'},
  ],
}) => {
  'id': id,
  'local_date': '2026-03-02',
  'start_at': start,
  'duration_s': duration,
  'sources': ['health_connect'],
  'routine': ?routine,
  'suggestions': routine == null ? suggestions : const [],
  'estimated': false,
};

void main() {
  late TestClock clock;
  late FakePulseServer server;
  late MemoryJsonStore store;
  late _Notifier notifier;
  late ProviderContainer container;
  late List<Map<String, Object?>> sessions;
  late Map<String, Object?> settings;
  late List<(String, Object?, String?)> picks;
  late List<Map<String, String>> listed;
  int? pickStatus;

  ProviderContainer newContainer() => ProviderContainer(
    overrides: [
      httpClientProvider.overrideWithValue(server.client),
      sessionStoreProvider.overrideWithValue(MemorySessionStore()),
      jsonStoreProvider.overrideWithValue(store),
      clockProvider.overrideWithValue(clock.call),
      deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
      sessionLockProvider.overrideWithValue(_OpenLock()),
      localNotifierProvider.overrideWithValue(notifier),
      routinePromptsLockProvider.overrideWithValue(_OpenLock()),
      timeZoneProvider.overrideWithValue(const FixedTimeZone(_zone)),
    ],
  );

  Future<void> signIn() async {
    final auth = container.read(authProvider.notifier);
    await auth.chooseServer('pulse.example.com');
    await auth.signIn(email: 'runner@example.com', password: 'correct horse');
  }

  RoutinePrompts prompts() => container.read(routinePromptsProvider);

  Future<void> upload(List<Map<String, dynamic>> samples) =>
      prompts().noteUploaded(HealthSource.healthConnect, samples);

  setUp(() {
    // 19:30 at UTC-5 on the day of the invented session, outside the quiet hours.
    clock = TestClock()..value = DateTime.utc(2026, 3, 3, 0, 30);
    server = FakePulseServer(now: clock.call);
    store = MemoryJsonStore();
    notifier = _Notifier();
    sessions = [session('health_connect:w-1')];
    settings = {
      'which_routine': true,
      'morning_recovery': true,
      'check_in_reminder': true,
      'check_in_time': '07:30',
      'garmin': true,
      'quiet_hours': false,
      'quiet_from': '22:00',
      'quiet_to': '06:30',
    };
    picks = [];
    listed = [];
    pickStatus = null;
    server.route = (request, account) {
      final path = request.url.path;
      if (account == null) return null;
      if (request.method == 'GET' && path == '/api/v1/strength-sessions') {
        listed.add(request.url.queryParameters);
        return json(200, {'sessions': sessions});
      }
      if (request.method == 'GET' && path == '/api/v1/notification-settings') {
        return json(200, settings);
      }
      final pick = RegExp(r'^/api/v1/strength-sessions/([^/]+)/routine$')
          .firstMatch(path);
      if (request.method == 'PUT' && pick != null) {
        picks.add((
          Uri.decodeComponent(pick[1]!),
          jsonDecode(request.body),
          request.headers['Idempotency-Key'],
        ));
        if (pickStatus case final status?) {
          return json(status, {'code': 'not_found', 'message': 'Not found'});
        }
        return json(200, session('health_connect:w-1'));
      }
      return null;
    };
    container = newContainer();
  });

  tearDown(() => container.dispose());

  test('asks about a new workout with the two likeliest routines', () async {
    await signIn();
    await upload([workout('w-1', title: 'Evening lift')]);
    expect(await prompts().prompt(), 1);

    final n = notifier.shown.single;
    expect(n.title, 'Strength session 18:10–19:02');
    expect(n.body, 'Which routine?');
    expect(n.id, RoutinePrompts.notificationId('health_connect:w-1'));
    expect(
      RoutinePromptPayload.decode(n.payload)?.recording,
      'health_connect:w-1',
    );
    expect(n.actions.map((a) => (a.id, a.label)), [
      ('r-a', 'Upper A'),
      ('r-b', 'Lower B'),
    ]);
    // The local dates around the workout, a day either side.
    expect(listed.single, {'from': '2026-03-01', 'to': '2026-03-03'});
    // No health value in the payload.
    expect(n.payload, isNot(contains('Evening lift')));

    // Asked once: neither the next run nor the same workout uploaded again asks again.
    expect(await prompts().prompt(), 0);
    await upload([workout('w-1', title: 'Evening lift (edited)')]);
    expect(await prompts().prompt(), 0);
    expect(notifier.shown, hasLength(1));
  });

  test('shows the time on a 12-hour clock when the units say so', () async {
    await store.write(
      UnitSettingsController.key,
      const UnitSettings(clock12h: true).toJson(),
    );
    await signIn();
    await upload([workout('w-1')]);
    await prompts().prompt();
    expect(notifier.shown.single.title, 'Strength session 6:10–7:02 pm');
    expect(
      RoutinePrompts.timeRange(
        DateTime.utc(2026, 1, 1, 11, 40),
        DateTime.utc(2026, 1, 1, 12, 30),
        clock12h: true,
      ),
      '11:40 am–12:30 pm',
    );
  });

  test('raises nothing for a session that has its routine, isn\'t strength, or has no routines to pick from', () async {
    sessions = [
      session(
        'health_connect:w-1',
        routine: {'id': 'r-a', 'name': 'Upper A', 'linked_by': 'title'},
      ),
      session(
        'garmin:42',
        start: '2026-03-02T20:00:00Z',
        duration: 1800,
        suggestions: const [],
      ),
    ];
    await signIn();
    await upload([
      workout('w-1', title: 'Upper A'),
      workout(
        'w-2',
        start: '2026-03-02T20:05:00Z',
        end: '2026-03-02T20:30:00Z',
      ),
      workout(
        'w-3',
        start: '2026-03-02T16:00:00Z',
        end: '2026-03-02T16:40:00Z',
        type: 'running',
      ),
    ]);
    expect(await prompts().prompt(), 0);
    expect(notifier.shown, isEmpty);
  });

  test('matches a workout to the session another source\'s recording leads', () async {
    sessions = [
      session('garmin:77', start: '2026-03-02T23:08:00Z', duration: 3300),
    ];
    await signIn();
    await upload([workout('w-1')]);
    expect(await prompts().prompt(), 1);
    // The pick goes to the phone's own recording, which stays with the session.
    expect(
      RoutinePromptPayload.decode(notifier.shown.single.payload)?.recording,
      'health_connect:w-1',
    );
    expect(notifier.shown.single.title, 'Strength session 18:08–19:03');
  });

  test('leaves out workouts older than a day and other samples', () async {
    await signIn();
    await upload([
      workout(
        'w-old',
        start: '2026-03-01T20:00:00Z',
        end: '2026-03-01T21:00:00Z',
      ),
      {
        'record_id': 's-1',
        'kind': 'steps',
        'start': '2026-03-02T23:00:00Z',
        'end': '2026-03-03T00:00:00Z',
        'utc_offset_min': -300,
        'steps': {'count': 100},
      },
    ]);
    expect(await prompts().prompt(), 0);
    expect(listed, isEmpty);
  });

  test('raises nothing when "which routine?" is off', () async {
    settings['which_routine'] = false;
    await signIn();
    await upload([workout('w-1')]);
    expect(await prompts().prompt(), 0);
    // Turning it back on doesn't bring the old workout back.
    settings['which_routine'] = true;
    expect(await prompts().prompt(), 0);
    expect(notifier.shown, isEmpty);
  });

  test('an unsent setting on the phone wins over the server\'s', () async {
    await signIn();
    await store.write(NotificationSettingsController.key, {
      ...const NotificationSettings(whichRoutine: false).toJson(),
      NotificationSettingsController.accountField: 'acct-1',
      NotificationSettingsController.unsentField: true,
    });
    await upload([workout('w-1')]);
    expect(await prompts().prompt(), 0);
  });

  test('waits through the quiet hours, then asks', () async {
    settings
      ..['quiet_hours'] = true
      ..['quiet_from'] = '00:00'
      ..['quiet_to'] = '01:00';
    // 00:30 on the phone's clock.
    clock.value = DateTime(2026, 3, 3, 0, 30);
    await signIn();
    await upload([
      workout(
        'w-1',
        start: clock.value
            .toUtc()
            .subtract(const Duration(hours: 1))
            .toIso8601String(),
        end: clock.value.toUtc().toIso8601String(),
      ),
    ]);
    sessions = [
      session(
        'health_connect:w-1',
        start: clock.value
            .toUtc()
            .subtract(const Duration(hours: 1))
            .toIso8601String(),
      ),
    ];
    expect(await prompts().prompt(), 0);
    clock.advance(const Duration(hours: 1));
    expect(await prompts().prompt(), 1);
  });

  test('keeps the workout waiting when the server can\'t be reached', () async {
    await signIn();
    await upload([workout('w-1')]);
    server.offline = true;
    expect(await prompts().prompt(), 0);
    server.offline = false;
    expect(await prompts().prompt(), 1);
  });

  test('raises nothing where actions can\'t be answered', () async {
    notifier.actions = false;
    await signIn();
    await upload([workout('w-1')]);
    expect(await prompts().prompt(), 0);
    expect(listed, isEmpty);
  });

  group('an action', () {
    test('picks the routine for the recording, once', () async {
      await signIn();
      await upload([workout('w-1')]);
      await prompts().prompt();
      final payload = notifier.shown.single.payload;

      expect(await prompts().answer(payload, 'r-b'), isTrue);
      expect(picks, hasLength(1));
      expect(picks.single.$1, 'health_connect:w-1');
      expect(picks.single.$2, {'routine_id': 'r-b', 'time_zone': _zone});
      expect(picks.single.$3, isNotNull);
      // Nothing left to send.
      await prompts().prompt();
      expect(picks, hasLength(1));
    });

    test(
      'made offline is sent after the next upload, with the same key',
      () async {
        await signIn();
        await upload([workout('w-1')]);
        await prompts().prompt();
        final payload = notifier.shown.single.payload;

        server.offline = true;
        expect(await prompts().answer(payload, 'r-a'), isFalse);
        server.offline = false;
        await prompts().prompt();
        expect(picks.single.$1, 'health_connect:w-1');
        expect(picks.single.$2, {'routine_id': 'r-a', 'time_zone': _zone});
        final key = picks.single.$3;

        // Retried after a server error with the same key; dropped when refused for good.
        pickStatus = 503;
        expect(await prompts().answer(payload, 'r-b'), isFalse);
        await prompts().prompt();
        expect(picks.skip(1).map((p) => p.$3).toSet(), hasLength(1));
        expect(picks.last.$3, isNot(key));
        pickStatus = 404;
        await prompts().prompt();
        final sent = picks.length;
        pickStatus = null;
        await prompts().prompt();
        expect(picks, hasLength(sent));
      },
    );

    test('ignores a payload that isn\'t a prompt\'s', () async {
      await signIn();
      expect(
        await prompts().answer('{"id":"n-1","target":"/"}', 'r-a'),
        isFalse,
      );
      expect(picks, isEmpty);
    });

    test('runs with its own providers, as in the background', () async {
      await signIn();
      await upload([workout('w-1')]);
      await prompts().prompt();
      final payload = notifier.shown.single.payload;
      final sessionStore = container.read(sessionStoreProvider);
      expect(
        await runRoutineAction(
          payload,
          'r-a',
          overrides: [
            httpClientProvider.overrideWithValue(server.client),
            sessionStoreProvider.overrideWithValue(sessionStore),
            jsonStoreProvider.overrideWithValue(store),
            clockProvider.overrideWithValue(clock.call),
            deviceNameProvider.overrideWithValue(const AsyncData('Test phone')),
            sessionLockProvider.overrideWithValue(_OpenLock()),
            localNotifierProvider.overrideWithValue(notifier),
            routinePromptsLockProvider.overrideWithValue(_OpenLock()),
            timeZoneProvider.overrideWithValue(const FixedTimeZone(_zone)),
          ],
        ),
        isTrue,
      );
      expect(picks.single.$2, {'routine_id': 'r-a', 'time_zone': _zone});
    });
  });

  test('another account starts afresh, and signing out forgets', () async {
    await signIn();
    await upload([workout('w-1')]);
    await container.read(authProvider.notifier).signOut();
    expect(await store.read(RoutinePrompts.stateKey), isNull);
  });

  test('the upload notes the workouts of each page it sent', () async {
    await signIn();
    final noted = <(HealthSource, int)>[];
    final sync = HealthSync(
      store: store,
      health: _OneWorkout(),
      api: container.read(apiProvider),
      source: HealthSource.healthConnect,
      lock: _OpenLock(),
      now: clock.call,
      accountId: () async => 'acct-1',
      onSent: (source, samples) async => noted.add((source, samples.length)),
    );
    server.route = (request, account) =>
        request.url.path == '/api/v1/health/samples'
        ? json(200, {
            'stored': 1,
            'updated': 0,
            'unchanged': 0,
            'deleted': 0,
            'rejected': <Object>[],
          })
        : null;
    expect(await sync.run(), HealthSyncOutcome.done);
    expect(noted, [(HealthSource.healthConnect, 1)]);
  });
}

class _OneWorkout implements PulseHealth {
  @override
  Future<HealthStoreStatus> status() async => HealthStoreStatus.available;

  @override
  Future<Set<HealthDataType>> grantedTypes() async => {HealthDataType.workout};

  @override
  Future<Set<HealthDataType>> requestPermissions(
    Set<HealthDataType> types,
  ) async => types;

  @override
  Future<HealthPage> read(
    HealthDataType type, {
    String? anchor,
    required DateTime since,
  }) async => HealthPage(
    samples: [workout('w-1')],
    deletedRecordIds: const [],
    anchor: 'a-1',
    hasMore: false,
  );

  @override
  Future<void> anchorSaved(String anchor) async {}
}
