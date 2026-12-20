// Training zones: how the server's zones are worded, and the changes the screen sends, against an invented server.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart' as api;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/zones/zones_data.dart';
import 'package:pulse/zones/zones_screen.dart';

import '../support/fake_server.dart';

final today = DateTime(2026, 12, 19);

api.KindZones kind(
  api.ZoneKind kind,
  api.ZoneMethod method, {
  api.ZoneThresholds thresholds = const api.ZoneThresholds(),
  List<api.Zone>? zones,
  List<String> missing = const [],
  List<int>? bounds,
}) => api.KindZones(
  kind: kind,
  unit: api.ZoneUnit.bpm,
  method: method,
  thresholds: thresholds,
  zones: zones,
  missing: missing,
  bounds: bounds,
);

void main() {
  group('wording', () {
    test(
      'heart-rate zones by % of LTHR: zone 1 below zone 2, the last open',
      () {
        final rows = zoneRows(
          kind(
            api.ZoneKind.heartRateRunning,
            api.ZoneMethod.lthr,
            thresholds: const api.ZoneThresholds(
              lthrBpm: api.Threshold(
                value: 172,
                source: api.ThresholdSource.manual,
              ),
            ),
            zones: const [
              api.Zone(number: 1, high: 145),
              api.Zone(number: 2, low: 146, high: 154),
              api.Zone(number: 3, low: 155, high: 162),
              api.Zone(number: 4, low: 163, high: 171),
              api.Zone(number: 5, low: 172),
            ],
          ),
          const PaceUnits(),
        );
        expect(rows.map((r) => r.range), [
          '< 146',
          '146–154',
          '155–162',
          '163–171',
          '172+',
        ]);
        expect(rows.map((r) => r.name).first, 'Recovery');
        // The bar draws zone 1 from 81% and zone 5 to 106% of LTHR, as the card does.
        expect(rows.map((r) => r.weight), [7, 9, 8, 9, 10]);
      },
    );

    test('power zones are seven, from 0 to twice FTP on the bar', () {
      final rows = zoneRows(
        kind(
          api.ZoneKind.power,
          api.ZoneMethod.coggan,
          thresholds: const api.ZoneThresholds(
            ftpW: api.Threshold(value: 285, source: api.ThresholdSource.test),
          ),
          zones: const [
            api.Zone(number: 1, high: 159),
            api.Zone(number: 2, low: 160, high: 216),
            api.Zone(number: 3, low: 217, high: 258),
            api.Zone(number: 4, low: 259, high: 301),
            api.Zone(number: 5, low: 302, high: 344),
            api.Zone(number: 6, low: 345, high: 429),
            api.Zone(number: 7, low: 430),
          ],
        ),
        const PaceUnits(),
      );
      expect(rows.first.range, '< 160');
      expect(rows.last.range, '430+');
      expect(rows.last.name, 'Neuromuscular');
      expect(rows.map((r) => r.weight), [160, 57, 42, 43, 43, 85, 140]);
    });

    test('run paces are shown per mile in imperial units', () {
      final rows = zoneRows(
        api.KindZones(
          kind: api.ZoneKind.runPace,
          unit: api.ZoneUnit.sPerKm,
          method: api.ZoneMethod.thresholdPace,
          thresholds: const api.ZoneThresholds(),
          zones: const [
            api.Zone(number: 1, low: 335),
            api.Zone(number: 2, low: 296, high: 335),
            api.Zone(number: 3, low: 276, high: 296),
            api.Zone(number: 4, low: 257, high: 276),
            api.Zone(number: 5, high: 257),
          ],
          missing: const [],
        ),
        const PaceUnits(miles: true),
      );
      expect(rows.first.range, 'slower than 8:59');
      expect(rows[1].range, '7:56–8:59');
      expect(rows.last.range, 'faster than 6:54');
    });

    test('says what zones lack', () {
      expect(
        missingText(
          kind(
            api.ZoneKind.heartRateRunning,
            api.ZoneMethod.heartRateReserve,
            missing: const ['max_hr_bpm', 'resting_hr_bpm'],
          ),
        ),
        'Add your max heart rate and resting heart rate to see these zones.',
      );
      expect(
        missingText(
          kind(
            api.ZoneKind.heartRateRunning,
            api.ZoneMethod.custom,
            missing: const ['bounds'],
          ),
        ),
        'Set where zones 2 to 5 start to see these zones.',
      );
    });

    test('words a suggested FTP from its power bests', () {
      final s = api.ZoneSuggestion(
        id: 's1',
        kind: api.ZoneKind.power,
        threshold: api.ThresholdName.ftpW,
        value: 292,
        current: 285,
        source: api.ThresholdSource.workout,
        detectedOn: '2026-12-15',
        basis: const {'best_5min_w': 331, 'best_20min_w': 281, 'days': 90},
        createdAt: DateTime.utc(2026, 12, 15),
      );
      final view = suggestionView(s, const PaceUnits(), today);
      expect(view.title, 'Suggested FTP: 292 W');
      expect(
        view.body,
        "From Tuesday's 5-minute best of 331 W and your 20-minute best of 281 W in the last 90 days.",
      );
      expect(view.accept, 'Use 292 W');
      expect(view.keep, 'Keep 285 W');
    });

    test('words where a threshold came from', () {
      expect(
        thresholdSource(
          const api.Threshold(
            value: 172,
            source: api.ThresholdSource.garmin,
            measuredOn: '2026-11-12',
          ),
          today,
        ),
        'Detected by Garmin on 12 Nov',
      );
      expect(
        thresholdSource(
          const api.Threshold(
            value: 172,
            source: api.ThresholdSource.race,
            measuredOn: '2025-11-08',
          ),
          today,
        ),
        'From a race on 8 Nov 2025',
      );
    });

    test('words a test, a race and the values Pulse works out', () {
      String from(
        api.ThresholdSource source, {
        String? protocol,
        String? derived,
        int? days,
        api.ZoneKind? kind,
      }) => thresholdSource(
        api.Threshold(
          value: 180,
          source: source,
          measuredOn: '2026-10-03',
          protocol: protocol,
          derived: derived,
          days: days,
        ),
        today,
        kind: kind,
      );
      expect(
        from(api.ThresholdSource.test, protocol: 'ramp'),
        'Ramp test on 3 Oct',
      );
      expect(
        from(api.ThresholdSource.test, protocol: '20_min'),
        'From a 20-min test on 3 Oct',
      );
      expect(
        from(api.ThresholdSource.test, protocol: '400_200'),
        'From a 400 m + 200 m test on 3 Oct',
      );
      expect(
        from(api.ThresholdSource.race, protocol: '10k'),
        'From your 10 km race on 3 Oct',
      );
      // A protocol this app doesn't know reads as its source.
      expect(
        from(api.ThresholdSource.test, protocol: 'step_test'),
        'From a test on 3 Oct',
      );
      expect(
        from(
          api.ThresholdSource.workout,
          derived: 'highest_seen',
          days: 365,
          kind: api.ZoneKind.heartRateRunning,
        ),
        'Highest seen in your runs, 12 months',
      );
      expect(
        from(
          api.ThresholdSource.workout,
          derived: 'highest_seen',
          days: 365,
          kind: api.ZoneKind.heartRateCycling,
        ),
        'Highest seen on the bike, 12 months',
      );
      expect(
        from(api.ThresholdSource.workout, derived: 'sleep_average', days: 7),
        '7-day average from sleep',
      );
    });

    test('names the app a weigh-in came from when it knows it', () {
      String from(String source, [String? origin]) => weightSource(
        api.ZoneBodyWeight(
          kg: 70,
          measuredOn: '2026-12-18',
          source: source,
          origin: origin,
        ),
      );
      expect(
        from('health_connect', 'com.garmin.android.apps.connectmobile'),
        'From Garmin Connect',
      );
      expect(from('healthkit', 'com.withings.wiScaleNG'), 'From Withings');
      expect(
        from('health_connect', 'com.example.scale'),
        'From Health Connect',
      );
      expect(from('healthkit'), 'From Apple Health');
      expect(from('macrofactor'), 'From MacroFactor');
    });

    test('offers the tests and races each threshold takes', () {
      List<String> labels(api.ThresholdName n) => [
        for (final o in thresholdOrigins(n)) o.label,
      ];
      expect(labels(api.ThresholdName.ftpW), [
        'Set by you',
        'Ramp test',
        '20-min test',
      ]);
      expect(labels(api.ThresholdName.cssSPer100m), [
        'Set by you',
        '400 m + 200 m test',
      ]);
      expect(labels(api.ThresholdName.maxHrBpm), ['Set by you']);
      final ramp = originOf(
        const api.Threshold(
          value: 285,
          source: api.ThresholdSource.test,
          protocol: 'ramp',
        ),
        thresholdOrigins(api.ThresholdName.ftpW),
      );
      expect(ramp.label, 'Ramp test');
    });

    test('words a derived suggestion', () {
      final view = suggestionView(
        api.ZoneSuggestion(
          id: 'sug-2',
          kind: api.ZoneKind.heartRateRunning,
          threshold: api.ThresholdName.maxHrBpm,
          value: 189,
          current: 185,
          source: api.ThresholdSource.workout,
          detectedOn: '2026-11-20',
          basis: const {'days': 365, 'activities': 41},
          derived: 'highest_seen',
          createdAt: DateTime.utc(2026, 12, 19, 4),
        ),
        const PaceUnits(),
        today,
      );
      expect(
        view.body,
        'The highest heart rate in your runs in the last 12 months, on 20 Nov.',
      );
      expect(view.accept, 'Use 189 bpm');
    });

    test('reads paces and rounds half to even', () {
      expect(parsePace('4:20'), 260);
      expect(parsePace('4:7'), isNull);
      expect(parsePace('260'), 260);
      expect(roundHalfEven(120.5), 120);
      expect(roundHalfEven(121.5), 122);
      expect(roundHalfEven(139.32), 139);
    });

    test('adds weight and W/kg under FTP, critical speed under pace', () {
      const estimates = api.ZoneEstimates(
        weight: api.ZoneBodyWeight(
          kg: 78.4,
          measuredOn: '2026-12-15',
          source: 'healthkit',
        ),
        wPerKg: 3.64,
        criticalSpeed: api.CriticalSpeed(
          mPerS: 3.92,
          paceSPerKm: 255,
          dPrimeM: 180,
          days: 90,
          efforts: [],
        ),
        missing: [],
      );
      List<(String, String, String)> rows(
        api.ZoneKind k,
        api.ZoneEstimates? e, [
        PaceUnits units = const PaceUnits(),
      ]) => [
        for (final r in estimateRows(k, e, units)) (r.title, r.value, r.source),
      ];
      expect(rows(api.ZoneKind.power, estimates), [
        ('Weight', '78.4 kg', 'From Apple Health'),
        ('W/kg', '3.64', 'FTP per kg'),
      ]);
      expect(
        rows(api.ZoneKind.power, estimates, const PaceUnits(pounds: true))[0],
        ('Weight', '172.8 lb', 'From Apple Health'),
      );
      expect(rows(api.ZoneKind.runPace, estimates), [
        ('Critical speed', '3.9 m/s', 'Estimated from runs, 90 days'),
      ]);
      expect(rows(api.ZoneKind.swimPace, estimates), isEmpty);
      // An earlier server sends none.
      expect(rows(api.ZoneKind.power, null), isEmpty);

      // Each says what it lacks.
      const none = api.ZoneEstimates(missing: ['weight', 'ftp_w', 'run_bests']);
      expect(rows(api.ZoneKind.power, none), [
        ('Weight', 'Not set', 'Weigh in to see your W/kg'),
        ('W/kg', 'Not set', 'Needs your FTP'),
      ]);
      expect(
        rows(api.ZoneKind.power, const api.ZoneEstimates(missing: ['weight'])),
        [
          ('Weight', 'Not set', 'Weigh in to see your W/kg'),
          ('W/kg', 'Not set', 'Needs your weight'),
        ],
      );
      expect(rows(api.ZoneKind.runPace, none), [
        (
          'Critical speed',
          'Not enough runs',
          'Needs 400 m to 5 km bests from the last 90 days',
        ),
      ]);
    });
  });

  group('the screen', () {
    late TestClock clock;
    late FakePulseServer server;
    late ProviderContainer container;
    late Map<String, Object?> zones;

    Map<String, Object?> hr(String kind) => {
      'kind': kind,
      'unit': 'bpm',
      'method': 'lthr',
      'thresholds': {
        'lthr_bpm': {'value': 172, 'source': 'manual'},
      },
      'zones': [
        {'number': 1, 'high': 145},
        {'number': 2, 'low': 146, 'high': 154},
        {'number': 3, 'low': 155, 'high': 162},
        {'number': 4, 'low': 163, 'high': 171},
        {'number': 5, 'low': 172},
      ],
      'missing': <String>[],
    };

    setUp(() async {
      clock = TestClock();
      server = FakePulseServer(now: clock.call);
      zones = {
        'kinds': [
          hr('heart_rate_running'),
          {
            ...hr('heart_rate_cycling'),
            'thresholds': <String, Object>{},
            'zones': null,
            'missing': ['lthr_bpm'],
          },
          hr('heart_rate_other'),
          {
            'kind': 'run_pace',
            'unit': 's_per_km',
            'method': 'threshold_pace',
            'thresholds': <String, Object>{},
            'missing': ['threshold_pace_s_per_km'],
          },
          {
            'kind': 'power',
            'unit': 'w',
            'method': 'coggan',
            'thresholds': {
              'ftp_w': {'value': 285, 'source': 'test'},
            },
            'missing': <String>[],
            'zones': [
              {'number': 1, 'high': 159},
              {'number': 2, 'low': 160, 'high': 216},
              {'number': 3, 'low': 217, 'high': 258},
              {'number': 4, 'low': 259, 'high': 301},
              {'number': 5, 'low': 302, 'high': 344},
              {'number': 6, 'low': 345, 'high': 429},
              {'number': 7, 'low': 430},
            ],
          },
          {
            'kind': 'swim_pace',
            'unit': 's_per_100m',
            'method': 'css',
            'thresholds': <String, Object>{},
            'missing': ['css_s_per_100m'],
          },
        ],
        'suggestions': [
          {
            'id': 'sug-1',
            'kind': 'power',
            'threshold': 'ftp_w',
            'value': 292,
            'current': 285,
            'source': 'workout',
            'detected_on': '2026-02-28',
            'basis': {'best_5min_w': 331, 'best_20min_w': 281, 'days': 90},
            'created_at': '2026-02-28T18:00:00Z',
          },
        ],
        'update_from_garmin': true,
      };
      server.route = (request, account) {
        final path = request.url.path;
        final json = {'content-type': 'application/json'};
        if (request.method == 'GET' && path == '/api/v1/zones') {
          return http.Response(jsonEncode(zones), 200, headers: json);
        }
        if (request.method == 'PUT' && path.startsWith('/api/v1/zones/')) {
          final body = jsonDecode(request.body) as Map<String, Object?>;
          final kind = path.split('/').last;
          final updated = {
            ...(zones['kinds']! as List)
                .cast<Map<String, Object?>>()
                .firstWhere((k) => k['kind'] == kind),
            'method': body['method'],
            'thresholds': body['thresholds'] ?? <String, Object>{},
          };
          return http.Response(jsonEncode(updated), 200, headers: json);
        }
        if (path == '/api/v1/zone-suggestions/sug-1/accept') {
          zones['suggestions'] = <Object>[];
          final power = (zones['kinds']! as List)[4] as Map<String, Object?>;
          return http.Response(jsonEncode(power), 200, headers: json);
        }
        if (path == '/api/v1/zone-suggestions/sug-1/dismiss') {
          zones['suggestions'] = <Object>[];
          return http.Response('', 204);
        }
        if (request.method == 'PUT' && path == '/api/v1/zone-preferences') {
          zones['update_from_garmin'] =
              (jsonDecode(request.body) as Map)['update_from_garmin'];
          return http.Response(request.body, 200, headers: json);
        }
        return null;
      };
      container = testContainer(server: server, clock: clock);
      final auth = container.read(authProvider.notifier);
      await auth.chooseServer('pulse.example.com');
      await auth.signIn(email: 'runner@example.com', password: 'correct horse');
    });
    tearDown(() => container.dispose());

    Future<void> settle(WidgetTester tester) async {
      for (var i = 0; i < 5; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pumpAndSettle();
      }
    }

    Future<void> pump(WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 2400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            theme: pulseTheme(Brightness.dark),
            home: const ZonesRoute(),
          ),
        ),
      );
      await settle(tester);
    }

    List<http.Request> sent(String method, String path) => [
      for (final r in server.requests)
        if (r.method == method && r.url.path == path) r,
    ];

    testWidgets('shows the running heart-rate zones first', (tester) async {
      await pump(tester);
      expect(find.text('Running heart-rate zones'.toUpperCase()), findsOne);
      expect(find.text('< 146'), findsOneWidget);
      expect(find.text('172+'), findsOneWidget);
      expect(find.text('Set by you'), findsOneWidget);
    });

    testWidgets('says what a kind lacks', (tester) async {
      await pump(tester);
      await tester.tap(find.text('Cycling'));
      await settle(tester);
      expect(
        find.text('Add your lactate threshold hr to see these zones.'),
        findsNothing,
      );
      expect(find.textContaining('lactate threshold'), findsWidgets);
    });

    testWidgets('changes the method from today', (tester) async {
      await pump(tester);
      await tester.tap(find.text('% of heart-rate reserve'));
      await settle(tester);
      final put = sent('PUT', '/api/v1/zones/heart_rate_running').single;
      final body = jsonDecode(put.body) as Map<String, Object?>;
      expect(body['method'], 'heart_rate_reserve');
      expect(body['effective_from'], '2026-03-02');
      expect((body['thresholds']! as Map)['lthr_bpm'], {
        'value': 172,
        'source': 'manual',
      });
    });

    testWidgets('types a threshold in, checked against its range', (
      tester,
    ) async {
      await pump(tester);
      await tester.tap(find.bySemanticsLabel('Edit Lactate threshold HR'));
      await settle(tester);
      await tester.enterText(find.byType(TextField), '300');
      await tester.tap(find.text('Save'));
      await settle(tester);
      expect(find.text('Use from 80 to 230 bpm.'), findsOneWidget);
      expect(sent('PUT', '/api/v1/zones/heart_rate_running'), isEmpty);

      await tester.enterText(find.byType(TextField), '175');
      await tester.tap(find.text('Save'));
      await settle(tester);
      final body = jsonDecode(
        sent('PUT', '/api/v1/zones/heart_rate_running').single.body,
      ) as Map<String, Object?>;
      expect((body['thresholds']! as Map)['lthr_bpm'], {
        'value': 175,
        'source': 'manual',
        'measured_on': '2026-03-02',
      });
      expect(find.byType(TextField), findsNothing);
    });

    testWidgets('says which test a threshold came from', (tester) async {
      await pump(tester);
      await tester.tap(find.text('Power'));
      await settle(tester);
      await tester.tap(find.bySemanticsLabel('Edit FTP'));
      await settle(tester);
      await tester.enterText(find.byType(TextField), '290');
      await tester.tap(find.text('Ramp test'));
      await settle(tester);
      await tester.tap(find.text('Save'));
      await settle(tester);
      final body = jsonDecode(
        sent('PUT', '/api/v1/zones/power').single.body,
      ) as Map<String, Object?>;
      expect((body['thresholds']! as Map)['ftp_w'], {
        'value': 290,
        'source': 'test',
        'measured_on': '2026-03-02',
        'protocol': 'ramp',
      });
    });

    testWidgets('uses a suggested FTP', (tester) async {
      await pump(tester);
      await tester.tap(find.text('Power'));
      await settle(tester);
      expect(find.text('Suggested FTP: 292 W'), findsOneWidget);
      await tester.tap(find.text('Use 292 W'));
      await settle(tester);
      final accept = sent(
        'POST',
        '/api/v1/zone-suggestions/sug-1/accept',
      ).single;
      expect(jsonDecode(accept.body), {'effective_from': '2026-03-02'});
      expect(find.text('Suggested FTP: 292 W'), findsNothing);
    });

    testWidgets('keeps the FTP in force', (tester) async {
      await pump(tester);
      await tester.tap(find.text('Power'));
      await settle(tester);
      await tester.tap(find.text('Keep 285 W'));
      await settle(tester);
      expect(
        sent('POST', '/api/v1/zone-suggestions/sug-1/dismiss'),
        hasLength(1),
      );
      expect(find.text('Suggested FTP: 292 W'), findsNothing);
    });

    testWidgets('turns Update from Garmin off', (tester) async {
      await pump(tester);
      // The switch, after its row's title.
      await tester.tap(find.bySemanticsLabel('Update from Garmin').last);
      await settle(tester);
      final put = sent('PUT', '/api/v1/zone-preferences').single;
      expect(jsonDecode(put.body), {'update_from_garmin': false});
    });
  });
}
