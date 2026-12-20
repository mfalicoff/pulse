// Training zones against its design card, with the card's invented thresholds and zones.
import 'package:pulse/api/api.g.dart' as api;
import 'package:pulse/zones/zones_data.dart';
import 'package:pulse/zones/zones_screen.dart';

import '../design_cards/design_cards.dart';

final today = DateTime(2026, 12, 19);

api.Threshold t(int value, [api.ThresholdSource? source, String? on]) =>
    api.Threshold(
      value: value,
      source: source ?? api.ThresholdSource.manual,
      measuredOn: on,
    );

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
  required int lthr,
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
        lthrBpm: t(lthr, api.ThresholdSource.garmin, '2026-11-12'),
        maxHrBpm: t(maxHr),
        restingHrBpm: t(50),
      ),
      zones: zones,
      missing: const [],
    ),
    const [],
    const PaceUnits(),
    today,
  );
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
      thresholds: api.ZoneThresholds(ftpW: t(ftp, api.ThresholdSource.test)),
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
      ),
      wPerKg: double.parse((ftp / 78.4).toStringAsFixed(2)),
      missing: const ['run_bests'],
    ),
  );
  final [ftpRow, weight, wPerKg] = view.thresholds;
  // The card's source lines, which the API doesn't give the words for.
  return view.copyWith(
    thresholds: [
      ftpRow.withSource(
        ftp == 285 ? 'Ramp test on 3 Oct' : 'Suggested from your power curve',
      ),
      weight.withSource('From Garmin Index scale'),
      wPerKg,
    ],
  );
}

final runningLthr = heartRate(
  kind: api.ZoneKind.heartRateRunning,
  method: api.ZoneMethod.lthr,
  lthr: 172,
  maxHr: 191,
  zones: ascending(null, [146, 155, 163, 172]),
  sources: const [
    'Detected by Garmin on 12 Nov',
    'Highest seen in your runs, 12 months',
    '7-day average from sleep · updates itself',
  ],
);

ZonesScreen screen(String state) => switch (state) {
  'hr-cycling' => ZonesScreen(
    tab: ZoneTab.heartRate,
    sport: ZoneSport.cycling,
    view: heartRate(
      kind: api.ZoneKind.heartRateCycling,
      method: api.ZoneMethod.lthr,
      lthr: 166,
      maxHr: 184,
      zones: ascending(null, [141, 149, 158, 166]),
      sources: const [
        'From a 20-min test on 3 Oct',
        'Highest seen on the bike, 90 days',
        '7-day average from sleep · updates itself',
      ],
    ),
    updateFromGarmin: true,
  ),
  'hr-reserve' => ZonesScreen(
    tab: ZoneTab.heartRate,
    view: heartRate(
      kind: api.ZoneKind.heartRateRunning,
      method: api.ZoneMethod.heartRateReserve,
      lthr: 172,
      maxHr: 191,
      zones: ascending(120, [135, 149, 163, 177]),
      sources: const [
        'Detected by Garmin on 12 Nov',
        'Highest seen in your runs, 12 months',
        '7-day average from sleep · updates itself',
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
            thresholdPaceSPerKm: t(260, api.ThresholdSource.race, '2026-11-08'),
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
      final [pace, criticalSpeed] = view.thresholds;
      return view.copyWith(
        thresholds: [
          pace.withSource('From your 10 km race on 8 Nov'),
          criticalSpeed,
        ],
      );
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
            cssSPer100m: t(105, api.ThresholdSource.test, '2026-09-21'),
          ),
          zones: paces(const [123, 112, 108, 103]),
          missing: const [],
        ),
        const [],
        const PaceUnits(),
        today,
      );
      return view.copyWith(
        thresholds: [
          view.thresholds.single.withSource(
            'From a 400 m + 200 m test on 21 Sep',
          ),
        ],
      );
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
