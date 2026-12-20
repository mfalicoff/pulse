// Training zones against its design card, with the card's invented thresholds and zones.
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/api/api.g.dart' as api;
import 'package:pulse/zones/zones_data.dart';
import 'package:pulse/zones/zones_screen.dart';

import '../design_cards/design_cards.dart';

final today = DateTime(2026, 12, 19);

api.Threshold t(
  int value, [
  api.ThresholdSource? source,
  String? on,
  String? protocol,
]) => api.Threshold(
  value: value,
  source: source ?? api.ThresholdSource.manual,
  measuredOn: on,
  protocol: protocol,
);

/// A max or resting HR Pulse worked out, as the user accepted it.
api.Threshold derived(int value, String how, int days) => api.Threshold(
  value: value,
  source: api.ThresholdSource.workout,
  measuredOn: '2026-12-01',
  derived: how,
  days: days,
);

/// The card's resting HR line. The app says `7-day average from sleep`: Pulse suggests the average for the user to
/// accept rather than updating it itself (the owner's decision on 2026-12-20), so `· updates itself` is a follow-up
/// deviation in design/visual-comparisons.json.
const cardRestingHr = '7-day average from sleep · updates itself';

/// Heart-rate or power zones from where zones 2 on start, as the server gives them.
List<api.Zone> ascending(int? first, List<int> starts) => [
  api.Zone(number: 1, low: first, high: starts.first - 1),
  for (final (i, s) in starts.indexed)
    api.Zone(
      number: i + 2,
      low: s,
      high: i + 1 < starts.length ? starts[i + 1] - 1 : null,
    ),
];

/// Pace zones from four boundaries, slowest first.
List<api.Zone> paces(List<int> b) => [
  api.Zone(number: 1, low: b[0]),
  for (var i = 1; i < 4; i++)
    api.Zone(number: i + 1, low: b[i], high: b[i - 1]),
  api.Zone(number: 5, high: b[3]),
];

KindView heartRate({
  required api.ZoneKind kind,
  required api.ZoneMethod method,
  required api.Threshold lthr,
  required int maxHr,
  required List<api.Zone> zones,
  required List<String> sources,
}) {
  final view = kindView(
    api.KindZones(
      kind: kind,
      unit: api.ZoneUnit.bpm,
      method: method,
      thresholds: api.ZoneThresholds(
        lthrBpm: lthr,
        maxHrBpm: derived(maxHr, 'highest_seen', 365),
        restingHrBpm: derived(50, 'sleep_average', 7),
      ),
      zones: zones,
      missing: const [],
    ),
    const [],
    const PaceUnits(),
    today,
  );
  // The app's own lines, except where the card still differs (resting HR; cycling's max HR window).
  final words = [for (final r in view.thresholds) r.source];
  expect(words, [
    sources[0],
    sources[1].replaceAll('90 days', '12 months'),
    '7-day average from sleep',
  ]);
  return view.copyWith(
    thresholds: [
      for (final (i, r) in view.thresholds.indexed) r.withSource(sources[i]),
    ],
  );
}

KindView power(int ftp, {required bool suggested}) {
  final view = kindView(
    api.KindZones(
      kind: api.ZoneKind.power,
      unit: api.ZoneUnit.w,
      method: api.ZoneMethod.coggan,
      thresholds: api.ZoneThresholds(
        ftpW: ftp == 285
            ? t(ftp, api.ThresholdSource.test, '2026-10-03', 'ramp')
            : t(ftp, api.ThresholdSource.workout, '2026-12-15'),
      ),
      zones: ascending(
        null,
        [
          0.56,
          0.76,
          0.91,
          1.06,
          1.21,
          1.51,
        ].map((p) => roundHalfEven(ftp * p)).toList(),
      ),
      missing: const [],
    ),
    [
      if (suggested)
        api.ZoneSuggestion(
          id: 's1',
          kind: api.ZoneKind.power,
          threshold: api.ThresholdName.ftpW,
          value: 292,
          current: 285,
          source: api.ThresholdSource.workout,
          detectedOn: '2026-12-15',
          basis: const {'best_5min_w': 331, 'best_20min_w': 281, 'days': 90},
          createdAt: DateTime.utc(2026, 12, 15, 18),
        ),
    ],
    const PaceUnits(),
    today,
    estimates: api.ZoneEstimates(
      weight: const api.ZoneBodyWeight(
        kg: 78.4,
        measuredOn: '2026-12-15',
        source: 'health_connect',
        origin: 'com.garmin.android.apps.connectmobile',
      ),
      wPerKg: double.parse((ftp / 78.4).toStringAsFixed(2)),
      missing: const ['run_bests'],
    ),
  );
  final [ftpRow, weight, wPerKg] = view.thresholds;
  if (ftp == 285) expect(ftpRow.source, 'Ramp test on 3 Oct');
  // The app names the app a weigh-in came from (the owner's decision on 2026-12-20); the card names the scale. And an
  // FTP from the power curve isn't worked out yet. Both are follow-up deviations in design/visual-comparisons.json.
  expect(weight.source, 'From Garmin Connect');
  return view.copyWith(
    thresholds: [
      if (ftp == 285)
        ftpRow
      else
        ftpRow.withSource('Suggested from your power curve'),
      weight.withSource('From Garmin Index scale'),
      wPerKg,
    ],
  );
}

final runningLthr = heartRate(
  kind: api.ZoneKind.heartRateRunning,
  method: api.ZoneMethod.lthr,
  lthr: t(172, api.ThresholdSource.garmin, '2026-11-12'),
  maxHr: 191,
  zones: ascending(null, [146, 155, 163, 172]),
  sources: const [
    'Detected by Garmin on 12 Nov',
    'Highest seen in your runs, 12 months',
    cardRestingHr,
  ],
);

ZonesScreen screen(String state) => switch (state) {
  'hr-cycling' => ZonesScreen(
    tab: ZoneTab.heartRate,
    sport: ZoneSport.cycling,
    view: heartRate(
      kind: api.ZoneKind.heartRateCycling,
      method: api.ZoneMethod.lthr,
      lthr: t(166, api.ThresholdSource.test, '2026-10-03', '20_min'),
      maxHr: 184,
      zones: ascending(null, [141, 149, 158, 166]),
      sources: const [
        'From a 20-min test on 3 Oct',
        // The app reads 12 months for every sport (the owner's decision on 2026-12-20): a follow-up deviation.
        'Highest seen on the bike, 90 days',
        cardRestingHr,
      ],
    ),
    updateFromGarmin: true,
  ),
  'hr-reserve' => ZonesScreen(
    tab: ZoneTab.heartRate,
    view: heartRate(
      kind: api.ZoneKind.heartRateRunning,
      method: api.ZoneMethod.heartRateReserve,
      lthr: t(172, api.ThresholdSource.garmin, '2026-11-12'),
      maxHr: 191,
      zones: ascending(120, [135, 149, 163, 177]),
      sources: const [
        'Detected by Garmin on 12 Nov',
        'Highest seen in your runs, 12 months',
        cardRestingHr,
      ],
    ),
    updateFromGarmin: true,
  ),
  'pace' => ZonesScreen(
    tab: ZoneTab.runPace,
    view: () {
      final view = kindView(
        api.KindZones(
          kind: api.ZoneKind.runPace,
          unit: api.ZoneUnit.sPerKm,
          method: api.ZoneMethod.thresholdPace,
          thresholds: api.ZoneThresholds(
            thresholdPaceSPerKm: t(
              260,
              api.ThresholdSource.race,
              '2026-11-08',
              '10k',
            ),
          ),
          zones: paces(const [335, 296, 276, 257]),
          missing: const [],
        ),
        const [],
        const PaceUnits(),
        today,
        estimates: const api.ZoneEstimates(
          criticalSpeed: api.CriticalSpeed(
            mPerS: 3.92,
            paceSPerKm: 255,
            dPrimeM: 180,
            days: 90,
            efforts: [],
          ),
          missing: ['weight', 'ftp_w'],
        ),
      );
      expect(view.thresholds.first.source, 'From your 10 km race on 8 Nov');
      return view;
    }(),
    updateFromGarmin: true,
  ),
  'power' => ZonesScreen(
    tab: ZoneTab.power,
    view: power(285, suggested: true),
    updateFromGarmin: true,
  ),
  'power-accepted' => ZonesScreen(
    tab: ZoneTab.power,
    view: power(292, suggested: false),
    updateFromGarmin: true,
  ),
  'swim' => ZonesScreen(
    tab: ZoneTab.swim,
    view: () {
      final view = kindView(
        api.KindZones(
          kind: api.ZoneKind.swimPace,
          unit: api.ZoneUnit.sPer100m,
          method: api.ZoneMethod.css,
          thresholds: api.ZoneThresholds(
            cssSPer100m: t(
              105,
              api.ThresholdSource.test,
              '2026-09-21',
              '400_200',
            ),
          ),
          zones: paces(const [123, 112, 108, 103]),
          missing: const [],
        ),
        const [],
        const PaceUnits(),
        today,
      );
      expect(
        view.thresholds.single.source,
        'From a 400 m + 200 m test on 21 Sep',
      );
      return view;
    }(),
    updateFromGarmin: true,
  ),
  'auto-off' => ZonesScreen(
    tab: ZoneTab.heartRate,
    view: runningLthr,
    updateFromGarmin: false,
  ),
  _ => ZonesScreen(
    tab: ZoneTab.heartRate,
    view: runningLthr,
    updateFromGarmin: true,
  ),
};

void main() {
  testDesignCard('zones', (state) => screen(state.state));
}
