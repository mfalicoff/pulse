/// Training zones: the account's zones from `GET /zones`, what the Training zones screen shows of them, and the
/// changes it sends (a method, a threshold, Garmin's or custom boundaries, a suggestion accepted or dismissed, and
/// the Update from Garmin preference). The server computes every zone ([scoring.md, Zones](../../../../docs/pulse/scoring.md#zones));
/// the phone only words them.
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart' as api;
import '../auth/auth.dart';
import '../settings/preferences.dart';

/// The screen's four tabs.
enum ZoneTab {
  heartRate('Heart rate'),
  runPace('Run pace'),
  power('Power'),
  swim('Swim');

  const ZoneTab(this.label);

  final String label;
}

/// The sports that keep their own heart-rate zones.
enum ZoneSport {
  running('Running', 'Running', api.ZoneKind.heartRateRunning),
  cycling('Cycling', 'Cycling', api.ZoneKind.heartRateCycling),
  other('Other', 'Other sports', api.ZoneKind.heartRateOther);

  const ZoneSport(this.label, this.title, this.kind);

  /// On the sport's segment.
  final String label;

  /// In the zones card's title: `Running heart-rate zones`.
  final String title;
  final api.ZoneKind kind;
}

/// The heart-rate methods, in the card's order, with their titles and descriptions.
const heartRateMethods = [
  (
    api.ZoneMethod.lthr,
    '% of lactate threshold HR',
    'Friel. Best when LTHR is known from a test or the watch',
  ),
  (
    api.ZoneMethod.heartRateReserve,
    '% of heart-rate reserve',
    'Karvonen. Uses max and resting HR',
  ),
  (api.ZoneMethod.maxHr, '% of max HR', 'Simple; Garmin default'),
  (api.ZoneMethod.garmin, 'Use Garmin zones', 'Whatever is set on the watch'),
  (api.ZoneMethod.custom, 'Custom', 'Type each boundary yourself'),
];

/// What a threshold row edits: one of the kind's thresholds, or (for Garmin's and custom heart-rate zones) where a
/// zone starts.
@immutable
sealed class ZoneField {
  const ZoneField();
}

/// A threshold, such as LTHR or FTP.
class ThresholdField extends ZoneField {
  const ThresholdField(this.name);

  final api.ThresholdName name;

  @override
  bool operator ==(Object other) =>
      other is ThresholdField && other.name == name;

  @override
  int get hashCode => name.hashCode;
}

/// Where zone [zone] (2 to 5) starts, in Garmin's or custom heart-rate zones.
class BoundField extends ZoneField {
  const BoundField(this.zone);

  final int zone;

  @override
  bool operator ==(Object other) => other is BoundField && other.zone == zone;

  @override
  int get hashCode => zone.hashCode;
}

/// How a field's value is typed: whole numbers, or a pace as `m:ss`.
enum ZoneInput { number, pace }

/// A row of the thresholds card.
@immutable
class ThresholdRow {
  const ThresholdRow({
    required this.title,
    required this.value,
    required this.source,
    this.field,
    this.input = ZoneInput.number,
    this.unit = '',
    this.min = 0,
    this.max = 0,
    this.current,
    this.origins = const [],
    this.origin,
  });

  final String title;

  /// As shown: `172 bpm`, `4:20 /km`, or `Not set`.
  final String value;

  /// Where the value came from: `Detected by Garmin on 12 Nov`.
  final String source;

  /// What its edit button changes; null for a row that only shows a value.
  final ZoneField? field;
  final ZoneInput input;

  /// The unit typed in: `bpm`, `W`, `/km`, `/100 m`.
  final String unit;

  /// The range the server takes, in the unit typed in.
  final int min;
  final int max;

  /// The value now, in the unit typed in, to start the edit from.
  final int? current;

  /// How a value typed in may have been found (`Set by you`, a test, a race), offered when there are several.
  final List<ThresholdOrigin> origins;

  /// Which of [origins] the value now came from, to start the edit from.
  final ThresholdOrigin? origin;

  ThresholdRow withSource(String source) => ThresholdRow(
    title: title,
    value: value,
    source: source,
    field: field,
    input: input,
    unit: unit,
    min: min,
    max: max,
    current: current,
    origins: origins,
    origin: origin,
  );
}

/// One zone as the zones card lists it.
@immutable
class ZoneRow {
  const ZoneRow({
    required this.number,
    required this.name,
    required this.range,
    required this.weight,
  });

  /// 1 to 7: also the zone's colour.
  final int number;
  final String name;

  /// `146–154`, `< 160`, `172+`, `slower than 5:35`.
  final String range;

  /// Its share of the bar.
  final int weight;
}

/// A suggested threshold, as its banner words it.
@immutable
class SuggestionView {
  const SuggestionView({
    required this.id,
    required this.title,
    required this.body,
    required this.accept,
    required this.keep,
  });

  final String id;

  /// `Suggested FTP: 292 W`.
  final String title;

  /// Where it comes from.
  final String body;

  /// `Use 292 W`.
  final String accept;

  /// `Keep 285 W`, or `Not now` when there is no value to keep.
  final String keep;
}

/// What the screen shows of one kind of zones.
@immutable
class KindView {
  const KindView({
    required this.kind,
    required this.method,
    required this.thresholdsTitle,
    required this.thresholds,
    required this.zonesTitle,
    required this.unit,
    required this.zones,
    this.missing,
    this.suggestion,
  });

  final api.ZoneKind kind;
  final api.ZoneMethod method;

  /// The thresholds card's overline: `Thresholds`, `Cycling threshold`.
  final String thresholdsTitle;
  final List<ThresholdRow> thresholds;

  /// The zones card's overline: `Running heart-rate zones`, `Power zones · Coggan, % of FTP`.
  final String zonesTitle;

  /// `bpm`, `/km`, `watts`, `/100 m`.
  final String unit;

  /// Empty when [missing] says what they need.
  final List<ZoneRow> zones;

  /// What the zones need, worded: `Add your lactate threshold HR to see these zones.`
  final String? missing;

  /// The oldest pending suggestion for this kind.
  final SuggestionView? suggestion;

  KindView copyWith({
    List<ThresholdRow>? thresholds,
    SuggestionView? suggestion,
    bool clearSuggestion = false,
  }) => KindView(
    kind: kind,
    method: method,
    thresholdsTitle: thresholdsTitle,
    thresholds: thresholds ?? this.thresholds,
    zonesTitle: zonesTitle,
    unit: unit,
    zones: zones,
    missing: missing,
    suggestion: clearSuggestion ? null : suggestion ?? this.suggestion,
  );
}

const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

const _weekdays = [
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
  'Sunday',
];

/// [date] as `YYYY-MM-DD`.
String localDate(DateTime date) =>
    '${date.year.toString().padLeft(4, '0')}-'
    '${date.month.toString().padLeft(2, '0')}-'
    '${date.day.toString().padLeft(2, '0')}';

DateTime? _parseDate(String? text) {
  if (text == null) return null;
  final parsed = DateTime.tryParse(text);
  return parsed == null
      ? null
      : DateTime(parsed.year, parsed.month, parsed.day);
}

/// `12 Nov`, or `12 Nov 2025` outside [today]'s year.
String shortDate(DateTime date, DateTime today) =>
    '${date.day} ${_months[date.month - 1]}'
    '${date.year == today.year ? '' : ' ${date.year}'}';

/// Rounds half to even, as the server does.
int roundHalfEven(double x) {
  final r = x.roundToDouble();
  if ((x - x.truncateToDouble()).abs() == 0.5 && r % 2 != 0) {
    return (r - x.sign).toInt();
  }
  return r.toInt();
}

/// [seconds] as `m:ss`.
String formatPace(int seconds) =>
    '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';

/// `m:ss` (or a number of seconds) as seconds; null when it isn't one.
int? parsePace(String text) {
  final t = text.trim();
  final m = RegExp(r'^(\d{1,2}):([0-5]\d)$').firstMatch(t);
  if (m != null) return int.parse(m[1]!) * 60 + int.parse(m[2]!);
  return int.tryParse(t);
}

const _kmPerMile = 1.609344;
const _metresPerYard = 0.9144;

/// How paces are shown: per km or mile, per 100 m or 100 yd.
@immutable
class PaceUnits {
  const PaceUnits({
    this.miles = false,
    this.yards = false,
    this.pounds = false,
  });

  factory PaceUnits.of(UnitSettings units) => PaceUnits(
    miles: units.distance == UnitPair.imperial,
    yards: units.pool == UnitPair.imperial,
    pounds: units.weight == UnitPair.imperial,
  );

  final bool miles;
  final bool yards;

  /// Body weight in pounds rather than kilograms.
  final bool pounds;

  String get run => miles ? '/mi' : '/km';
  String get swim => yards ? '/100 yd' : '/100 m';

  /// Seconds per km in the run unit, and back.
  int runFromKm(int s) => miles ? (s * _kmPerMile).round() : s;
  int runToKm(int s) => miles ? (s / _kmPerMile).round() : s;

  /// Seconds per 100 m in the swim unit, and back.
  int swimFrom100m(int s) => yards ? (s * _metresPerYard).round() : s;
  int swimTo100m(int s) => yards ? (s / _metresPerYard).round() : s;
}

/// The words for a threshold.
({String title, String short, String unit}) thresholdWords(
  api.ThresholdName name,
) => switch (name) {
  api.ThresholdName.lthrBpm => (
    title: 'Lactate threshold HR',
    short: 'LTHR',
    unit: 'bpm',
  ),
  api.ThresholdName.maxHrBpm => (
    title: 'Max heart rate',
    short: 'max HR',
    unit: 'bpm',
  ),
  api.ThresholdName.restingHrBpm => (
    title: 'Resting heart rate',
    short: 'resting HR',
    unit: 'bpm',
  ),
  api.ThresholdName.ftpW => (title: 'FTP', short: 'FTP', unit: 'W'),
  api.ThresholdName.thresholdPaceSPerKm => (
    title: 'Threshold pace',
    short: 'threshold pace',
    unit: '/km',
  ),
  api.ThresholdName.cssSPer100m => (
    title: 'Critical swim speed',
    short: 'CSS',
    unit: '/100 m',
  ),
};

/// The range the server takes for a threshold, in its own unit.
(int, int) thresholdRange(api.ThresholdName name) => switch (name) {
  api.ThresholdName.lthrBpm => (80, 230),
  api.ThresholdName.maxHrBpm => (100, 240),
  api.ThresholdName.restingHrBpm => (25, 120),
  api.ThresholdName.ftpW => (30, 2000),
  api.ThresholdName.thresholdPaceSPerKm => (120, 1200),
  api.ThresholdName.cssSPer100m => (45, 300),
};

/// Garmin's and custom boundaries are heart rates from 30 to 250.
const boundRange = (30, 250);

api.Threshold? thresholdOf(api.ZoneThresholds t, api.ThresholdName name) =>
    switch (name) {
      api.ThresholdName.lthrBpm => t.lthrBpm,
      api.ThresholdName.maxHrBpm => t.maxHrBpm,
      api.ThresholdName.restingHrBpm => t.restingHrBpm,
      api.ThresholdName.ftpW => t.ftpW,
      api.ThresholdName.thresholdPaceSPerKm => t.thresholdPaceSPerKm,
      api.ThresholdName.cssSPer100m => t.cssSPer100m,
    };

/// [t] with [name] set to [value] (or removed).
api.ZoneThresholds withThreshold(
  api.ZoneThresholds t,
  api.ThresholdName name,
  api.Threshold? value,
) {
  api.Threshold? pick(api.ThresholdName n) =>
      n == name ? value : thresholdOf(t, n);
  return api.ZoneThresholds(
    lthrBpm: pick(api.ThresholdName.lthrBpm),
    maxHrBpm: pick(api.ThresholdName.maxHrBpm),
    restingHrBpm: pick(api.ThresholdName.restingHrBpm),
    ftpW: pick(api.ThresholdName.ftpW),
    thresholdPaceSPerKm: pick(api.ThresholdName.thresholdPaceSPerKm),
    cssSPer100m: pick(api.ThresholdName.cssSPer100m),
  );
}

/// A threshold's value as shown: `172 bpm`, `285 W`, `4:20 /km`, `1:45 /100 m`.
String formatThreshold(api.ThresholdName name, int value, PaceUnits units) =>
    switch (name) {
      api.ThresholdName.thresholdPaceSPerKm =>
        '${formatPace(units.runFromKm(value))} ${units.run}',
      api.ThresholdName.cssSPer100m =>
        '${formatPace(units.swimFrom100m(value))} ${units.swim}',
      _ => '$value ${thresholdWords(name).unit}',
    };

/// How long a derived threshold looked back: `12 months` for a year, else `90 days`.
String _window(int days) =>
    days % 365 == 0 ? '${days ~/ 365 * 12} months' : '$days days';

/// Where a [kind]'s activities happened, as in `Highest seen in your runs`.
String _sportPlace(api.ZoneKind? kind) => switch (kind) {
  api.ZoneKind.heartRateRunning => 'in your runs',
  api.ZoneKind.heartRateCycling => 'on the bike',
  _ => 'in your workouts',
};

/// A test or race [protocol], as in `From a 20-min test` or `From your 10 km race`; null for one this app doesn't know.
String? _protocolWords(String? protocol) => switch (protocol) {
  'ramp' => 'Ramp test',
  '20_min' => 'From a 20-min test',
  '30_min' => 'From a 30-min test',
  '400_200' => 'From a 400 m + 200 m test',
  '5k' => 'From your 5 km race',
  '10k' => 'From your 10 km race',
  'half_marathon' => 'From your half marathon',
  'marathon' => 'From your marathon',
  _ => null,
};

/// Where a threshold of [kind] came from: `Detected by Garmin on 12 Nov`, `Ramp test on 3 Oct`,
/// `Highest seen in your runs, 12 months`, `7-day average from sleep`, `Set by you`.
String thresholdSource(api.Threshold t, DateTime today, {api.ZoneKind? kind}) {
  final date = _parseDate(t.measuredOn);
  final on = date == null ? '' : ' on ${shortDate(date, today)}';
  final days = t.days;
  if (t.source == api.ThresholdSource.workout && days != null) {
    switch (t.derived) {
      case 'highest_seen':
        return 'Highest seen ${_sportPlace(kind)}, ${_window(days)}';
      case 'sleep_average':
        return '$days-day average from sleep';
    }
  }
  final protocol = _protocolWords(t.protocol);
  if (protocol != null &&
      (t.source == api.ThresholdSource.test ||
          t.source == api.ThresholdSource.race)) {
    return '$protocol$on';
  }
  return switch (t.source) {
    api.ThresholdSource.garmin => 'Detected by Garmin$on',
    api.ThresholdSource.test => 'From a test$on',
    api.ThresholdSource.race => 'From a race$on',
    api.ThresholdSource.workout => 'From a workout$on',
    api.ThresholdSource.manual => 'Set by you$on',
  };
}

/// How a typed threshold was found, as the editor offers it: by the user, or a test or race of [protocol].
class ThresholdOrigin {
  const ThresholdOrigin(this.label, this.source, [this.protocol]);

  final String label;
  final api.ThresholdSource source;

  /// The test or race distance, as `Threshold.protocol`; null when typed in.
  final String? protocol;

  @override
  bool operator ==(Object other) =>
      other is ThresholdOrigin &&
      other.source == source &&
      other.protocol == protocol;

  @override
  int get hashCode => Object.hash(source, protocol);
}

const _typedIn = ThresholdOrigin('Set by you', api.ThresholdSource.manual);
const _races = [
  ThresholdOrigin('5 km race', api.ThresholdSource.race, '5k'),
  ThresholdOrigin('10 km race', api.ThresholdSource.race, '10k'),
  ThresholdOrigin('Half marathon', api.ThresholdSource.race, 'half_marathon'),
  ThresholdOrigin('Marathon', api.ThresholdSource.race, 'marathon'),
];
const _min20 = ThresholdOrigin(
  '20-min test',
  api.ThresholdSource.test,
  '20_min',
);
const _min30 = ThresholdOrigin(
  '30-min test',
  api.ThresholdSource.test,
  '30_min',
);

/// The short list the editor offers for [name]: typed in first, then the tests and races the server takes for it
/// (`contracts/openapi.yaml`, `Threshold.protocol`). Only `Set by you` for max and resting heart rate.
List<ThresholdOrigin> thresholdOrigins(
  api.ThresholdName name,
) => switch (name) {
  api.ThresholdName.lthrBpm => const [_typedIn, _min20, _min30, ..._races],
  api.ThresholdName.ftpW => const [
    _typedIn,
    ThresholdOrigin('Ramp test', api.ThresholdSource.test, 'ramp'),
    _min20,
  ],
  api.ThresholdName.thresholdPaceSPerKm => const [_typedIn, _min30, ..._races],
  api.ThresholdName.cssSPer100m => const [
    _typedIn,
    ThresholdOrigin('400 m + 200 m test', api.ThresholdSource.test, '400_200'),
  ],
  api.ThresholdName.maxHrBpm ||
  api.ThresholdName.restingHrBpm => const [_typedIn],
};

/// Which of [origins] [t] came from, to start the editor on; typed in when none.
ThresholdOrigin originOf(api.Threshold? t, List<ThresholdOrigin> origins) {
  if (t == null) return origins.first;
  return origins.firstWhere(
    (o) => o.source == t.source && o.protocol == t.protocol,
    orElse: () => origins.first,
  );
}

/// The thresholds each kind keeps, in the order the card lists them.
List<api.ThresholdName> kindThresholds(api.ZoneKind kind) => switch (kind) {
  api.ZoneKind.heartRateRunning ||
  api.ZoneKind.heartRateCycling ||
  api.ZoneKind.heartRateOther => const [
    api.ThresholdName.lthrBpm,
    api.ThresholdName.maxHrBpm,
    api.ThresholdName.restingHrBpm,
  ],
  api.ZoneKind.runPace => const [api.ThresholdName.thresholdPaceSPerKm],
  api.ZoneKind.power => const [api.ThresholdName.ftpW],
  api.ZoneKind.swimPace => const [api.ThresholdName.cssSPer100m],
};

bool _isHeartRate(api.ZoneKind kind) =>
    kind == api.ZoneKind.heartRateRunning ||
    kind == api.ZoneKind.heartRateCycling ||
    kind == api.ZoneKind.heartRateOther;

bool takesBounds(api.ZoneMethod m) =>
    m == api.ZoneMethod.garmin || m == api.ZoneMethod.custom;

const _fiveNames = ['Recovery', 'Aerobic base', 'Tempo', 'Threshold', 'VO2max'];
const _powerNames = [
  'Recovery',
  'Endurance',
  'Tempo',
  'Threshold',
  'VO2max',
  'Anaerobic',
  'Neuromuscular',
];
const _swimNames = ['Easy', 'Aerobic', 'Tempo', 'CSS', 'Fast'];

/// The zones card's rows for [k], with each zone's share of the bar.
List<ZoneRow> zoneRows(api.KindZones k, PaceUnits units) {
  final zones = k.zones;
  if (zones == null || zones.isEmpty) return const [];
  final names = switch (k.kind) {
    api.ZoneKind.power => _powerNames,
    api.ZoneKind.swimPace => _swimNames,
    _ => _fiveNames,
  };
  String name(int n) => n - 1 < names.length ? names[n - 1] : 'Zone $n';

  if (k.kind == api.ZoneKind.runPace || k.kind == api.ZoneKind.swimPace) {
    final run = k.kind == api.ZoneKind.runPace;
    String fmt(int s) =>
        formatPace(run ? units.runFromKm(s) : units.swimFrom100m(s));
    return [
      for (final z in zones)
        ZoneRow(
          number: z.number,
          name: name(z.number),
          range: switch ((z.low, z.high)) {
            (final low?, final high?) => '${fmt(low)}–${fmt(high)}',
            (final low?, null) => 'slower than ${fmt(low)}',
            (null, final high?) => 'faster than ${fmt(high)}',
            (null, null) => '',
          },
          // Paces share the bar evenly, as the card draws them.
          weight: 10,
        ),
    ];
  }

  // Heart rate and power: each zone from its start to the next one's.
  final t = k.thresholds;
  final starts = <int?>[for (final z in zones) z.low];
  for (var i = 1; i < zones.length; i++) {
    starts[i] ??= zones[i - 1].high == null ? null : zones[i - 1].high! + 1;
  }
  if (starts.length > 2 && starts[0] == null) {
    final lthr = t.lthrBpm?.value;
    starts[0] = k.kind == api.ZoneKind.power
        ? 0
        : k.method == api.ZoneMethod.lthr && lthr != null
        ? roundHalfEven(lthr * 0.81)
        : (starts[1] ?? 0) - ((starts[2] ?? 0) - (starts[1] ?? 0));
  }
  final last = zones.last;
  final maxHr = t.maxHrBpm?.value;
  final lastStart = starts.last ?? 0;
  final lastHigh = last.high;
  final end = lastHigh != null
      ? lastHigh + 1
      : switch (k.method) {
          api.ZoneMethod.coggan when t.ftpW != null => roundHalfEven(
            t.ftpW!.value * 2.0,
          ),
          api.ZoneMethod.lthr when t.lthrBpm != null => roundHalfEven(
            t.lthrBpm!.value * 1.06,
          ),
          _ when maxHr != null && maxHr > lastStart && _isHeartRate(k.kind) =>
            maxHr,
          _ =>
            lastStart +
                (starts.length > 1
                    ? lastStart - (starts[starts.length - 2] ?? lastStart)
                    : 10),
        };
  return [
    for (final (i, z) in zones.indexed)
      ZoneRow(
        number: z.number,
        name: name(z.number),
        range: switch ((z.low, z.high)) {
          (final low?, final high?) => '$low–$high',
          (null, final high?) => '< ${high + 1}',
          (final low?, null) => '$low+',
          (null, null) => '',
        },
        weight: () {
          final s = starts[i] ?? 0;
          final next = i + 1 < starts.length ? starts[i + 1] ?? end : end;
          return next - s < 1 ? 1 : next - s;
        }(),
      ),
  ];
}

/// What [k]'s zones need, worded; null when it has them.
String? missingText(api.KindZones k) {
  if (k.zones != null && k.zones!.isNotEmpty) return null;
  if (k.missing.contains('bounds')) {
    return 'Set where zones 2 to 5 start to see these zones.';
  }
  final names = [
    for (final m in k.missing)
      for (final n in api.ThresholdName.values)
        if (n.value == m)
          switch (n) {
            api.ThresholdName.lthrBpm => 'lactate threshold HR',
            api.ThresholdName.maxHrBpm => 'max heart rate',
            api.ThresholdName.restingHrBpm => 'resting heart rate',
            api.ThresholdName.ftpW => 'FTP',
            api.ThresholdName.thresholdPaceSPerKm => 'threshold pace',
            api.ThresholdName.cssSPer100m => 'critical swim speed',
          },
  ];
  if (names.isEmpty) return 'These zones need a threshold.';
  final list = names.length == 1
      ? names.single
      : '${names.sublist(0, names.length - 1).join(', ')} and ${names.last}';
  return 'Add your $list to see these zones.';
}

/// The banner for [s], told relative to [today].
SuggestionView suggestionView(
  api.ZoneSuggestion s,
  PaceUnits units,
  DateTime today,
) {
  final words = thresholdWords(s.threshold);
  final value = formatThreshold(s.threshold, s.value, units);
  final detected = _parseDate(s.detectedOn);
  final ago = detected == null ? null : today.difference(detected).inDays;
  final best5 = s.basis['best_5min_w'];
  final best20 = s.basis['best_20min_w'];
  final days = s.basis['days'];
  final String body;
  if (best5 != null && best20 != null && days != null) {
    final whose = ago == null
        ? 'your'
        : ago == 0
        ? "today's"
        : ago < 7
        ? "${_weekdays[detected!.weekday - 1]}'s"
        : 'your';
    final when = ago != null && ago >= 7
        ? ' on ${shortDate(detected!, today)}'
        : '';
    body =
        'From $whose 5-minute best of ${best5.round()} W$when and your '
        '20-minute best of ${best20.round()} W in the last ${days.round()} days.';
  } else if (s.derived == 'highest_seen' && days != null) {
    final on = detected == null ? '' : ', on ${shortDate(detected, today)}';
    body =
        'The highest heart rate ${_sportPlace(s.kind)} in the last '
        '${_window(days.round())}$on.';
  } else if (s.derived == 'sleep_average' && days != null) {
    body =
        'The average of your resting heart rate over the last '
        '${days.round()} nights.';
  } else {
    final on = detected == null ? '' : ' on ${shortDate(detected, today)}';
    body = switch (s.source) {
      api.ThresholdSource.garmin => 'Detected by Garmin$on.',
      api.ThresholdSource.test => 'From a test$on.',
      api.ThresholdSource.race => 'From a race$on.',
      api.ThresholdSource.workout => 'From a workout$on.',
      api.ThresholdSource.manual => 'Entered$on.',
    };
  }
  final short = words.short;
  return SuggestionView(
    id: s.id,
    title:
        'Suggested ${short[0].toUpperCase() == short[0] ? short : short[0].toUpperCase() + short.substring(1)}: $value',
    body: body,
    accept: 'Use $value',
    keep: s.current == null
        ? 'Not now'
        : 'Keep ${formatThreshold(s.threshold, s.current!, units)}',
  );
}

const _kgPerLb = 0.45359237;

/// The apps that write weigh-ins, by the package or bundle id the platform names them with.
const _weighInApps = {
  'com.garmin.android.apps.connectmobile': 'Garmin Connect',
  'com.garmin.connect.mobile': 'Garmin Connect',
  'com.withings.wiscale2': 'Withings',
  'com.withings.wiScaleNG': 'Withings',
  'com.fitbit.FitbitMobile': 'Fitbit',
  'com.sec.android.app.shealth': 'Samsung Health',
  'com.google.android.apps.fitness': 'Google Fit',
};

/// Where a weight comes from: `From MacroFactor`, `From Garmin Connect` for a known app, else `From Health Connect`
/// or `From Apple Health`.
String weightSource(api.ZoneBodyWeight w) {
  if (w.source == 'macrofactor') return 'From MacroFactor';
  final app = _weighInApps[w.origin];
  if (app != null) return 'From $app';
  return switch (w.source) {
    'health_connect' => 'From Health Connect',
    'healthkit' => 'From Apple Health',
    _ => 'From your weigh-ins',
  };
}

/// The rows the thresholds card adds for [kind] from [e]: weight and W/kg under FTP, critical speed under threshold
/// pace. None without estimates (an earlier server) or for other kinds.
List<ThresholdRow> estimateRows(
  api.ZoneKind kind,
  api.ZoneEstimates? e,
  PaceUnits units,
) {
  if (e == null) return const [];
  switch (kind) {
    case api.ZoneKind.power:
      final w = e.weight;
      final wPerKg = e.wPerKg;
      return [
        ThresholdRow(
          title: 'Weight',
          value: w == null
              ? 'Not set'
              : units.pounds
              ? '${(w.kg / _kgPerLb).toStringAsFixed(1)} lb'
              : '${w.kg.toStringAsFixed(1)} kg',
          source: w == null ? 'Weigh in to see your W/kg' : weightSource(w),
        ),
        ThresholdRow(
          title: 'W/kg',
          value: wPerKg == null ? 'Not set' : wPerKg.toStringAsFixed(2),
          source: wPerKg != null
              ? 'FTP per kg'
              : e.missing.contains('ftp_w')
              ? 'Needs your FTP'
              : 'Needs your weight',
        ),
      ];
    case api.ZoneKind.runPace:
      final cs = e.criticalSpeed;
      return [
        ThresholdRow(
          title: 'Critical speed',
          value: cs == null
              ? 'Not enough runs'
              : '${cs.mPerS.toStringAsFixed(1)} m/s',
          source: cs == null
              ? 'Needs 400 m to 5 km bests from the last 90 days'
              : 'Estimated from runs, ${cs.days} days',
        ),
      ];
    default:
      return const [];
  }
}

/// What the screen shows of [k], with [suggestions] pending and the [estimates] beside the thresholds.
KindView kindView(
  api.KindZones k,
  List<api.ZoneSuggestion> suggestions,
  PaceUnits units,
  DateTime today, {
  api.ZoneEstimates? estimates,
}) {
  final rows = <ThresholdRow>[];
  for (final name in kindThresholds(k.kind)) {
    final t = thresholdOf(k.thresholds, name);
    final (lo, hi) = thresholdRange(name);
    final (input, unit, min, max, current) = switch (name) {
      api.ThresholdName.thresholdPaceSPerKm => (
        ZoneInput.pace,
        units.run,
        units.runFromKm(lo),
        units.runFromKm(hi),
        t == null ? null : units.runFromKm(t.value),
      ),
      api.ThresholdName.cssSPer100m => (
        ZoneInput.pace,
        units.swim,
        units.swimFrom100m(lo),
        units.swimFrom100m(hi),
        t == null ? null : units.swimFrom100m(t.value),
      ),
      _ => (ZoneInput.number, thresholdWords(name).unit, lo, hi, t?.value),
    };
    rows.add(
      ThresholdRow(
        title: thresholdWords(name).title,
        value: t == null ? 'Not set' : formatThreshold(name, t.value, units),
        source: t == null
            ? 'Tap to add it'
            : thresholdSource(t, today, kind: k.kind),
        origins: thresholdOrigins(name),
        origin: originOf(t, thresholdOrigins(name)),
        field: ThresholdField(name),
        input: input,
        unit: unit,
        min: min,
        max: max,
        current: current,
      ),
    );
  }
  if (_isHeartRate(k.kind) && takesBounds(k.method)) {
    final bounds = k.bounds;
    for (var zone = 2; zone <= 5; zone++) {
      final b = bounds != null && bounds.length == 4 ? bounds[zone - 2] : null;
      rows.add(
        ThresholdRow(
          title: 'Zone $zone starts',
          value: b == null ? 'Not set' : '$b bpm',
          source: k.method == api.ZoneMethod.garmin
              ? 'As set on the watch'
              : 'Set by you',
          field: BoundField(zone),
          unit: 'bpm',
          min: boundRange.$1,
          max: boundRange.$2,
          current: b,
        ),
      );
    }
  }
  rows.addAll(estimateRows(k.kind, estimates, units));
  final pending = [
    for (final s in suggestions)
      if (s.kind == k.kind) s,
  ];
  return KindView(
    kind: k.kind,
    method: k.method,
    thresholdsTitle: switch (k.kind) {
      api.ZoneKind.runPace => 'Running threshold',
      api.ZoneKind.power => 'Cycling threshold',
      api.ZoneKind.swimPace => 'Swim threshold',
      _ => 'Thresholds',
    },
    thresholds: rows,
    zonesTitle: switch (k.kind) {
      api.ZoneKind.heartRateRunning => 'Running heart-rate zones',
      api.ZoneKind.heartRateCycling => 'Cycling heart-rate zones',
      api.ZoneKind.heartRateOther => 'Other sports heart-rate zones',
      api.ZoneKind.runPace => 'Pace zones · % of threshold pace',
      api.ZoneKind.power => 'Power zones · Coggan, % of FTP',
      api.ZoneKind.swimPace => 'Swim pace zones · from CSS',
    },
    unit: switch (k.kind) {
      api.ZoneKind.runPace => units.run,
      api.ZoneKind.power => 'watts',
      api.ZoneKind.swimPace => units.swim,
      _ => 'bpm',
    },
    zones: zoneRows(k, units),
    missing: missingText(k),
    suggestion: pending.isEmpty
        ? null
        : suggestionView(pending.first, units, today),
  );
}

/// The kind a tab and sport show.
api.ZoneKind kindFor(ZoneTab tab, ZoneSport sport) => switch (tab) {
  ZoneTab.heartRate => sport.kind,
  ZoneTab.runPace => api.ZoneKind.runPace,
  ZoneTab.power => api.ZoneKind.power,
  ZoneTab.swim => api.ZoneKind.swimPace,
};

/// The account's zones, read from the server and changed through it. Every change reads the zones again, since
/// one can start a version, clear a suggestion or dismiss several.
final zonesProvider =
    AsyncNotifierProvider.autoDispose<ZonesController, api.Zones>(
      ZonesController.new,
    );

class ZonesController extends AsyncNotifier<api.Zones> {
  @override
  Future<api.Zones> build() => ref.read(apiProvider).getZones();

  String get _today => localDate(ref.read(clockProvider)());

  api.KindZones? _kind(api.ZoneKind kind) {
    for (final k in state.value?.kinds ?? const <api.KindZones>[]) {
      if (k.kind == kind) return k;
    }
    return null;
  }

  Future<void> _refresh() async {
    state = AsyncData(await ref.read(apiProvider).getZones());
  }

  Future<void> _put(
    api.ZoneKind kind,
    api.ZoneMethod method,
    api.ZoneThresholds thresholds,
    List<int>? bounds,
  ) async {
    await ref
        .read(apiProvider)
        .putZones(
          kind,
          api.ZoneSetupRequest(
            effectiveFrom: _today,
            method: method,
            thresholds: thresholds,
            bounds: takesBounds(method) ? bounds : null,
          ),
        );
    await _refresh();
  }

  /// Works [kind]'s zones out by [method] from today, keeping its thresholds.
  Future<void> setMethod(api.ZoneKind kind, api.ZoneMethod method) async {
    final k = _kind(kind);
    if (k == null || k.method == method) return;
    await _put(kind, method, k.thresholds, k.bounds);
  }

  /// Sets [field] of [kind] to [value], entered by the user today, in the field's own unit (seconds per km or per
  /// 100 m for paces); a threshold as found by [origin] (typed in when null).
  Future<void> setField(
    api.ZoneKind kind,
    ZoneField field,
    int value, {
    ThresholdOrigin? origin,
  }) async {
    final k = _kind(kind);
    if (k == null) return;
    switch (field) {
      case ThresholdField(:final name):
        await _put(
          kind,
          k.method,
          withThreshold(
            k.thresholds,
            name,
            api.Threshold(
              value: value,
              source: origin?.source ?? api.ThresholdSource.manual,
              measuredOn: _today,
              protocol: origin?.protocol,
            ),
          ),
          k.bounds,
        );
      case BoundField(:final zone):
        final bounds = [...?(k.bounds?.length == 4 ? k.bounds : null)];
        if (bounds.isEmpty) {
          // Start from the zones in force, or an even spread under the max, so the new value has neighbours.
          final zones = k.zones;
          if (zones != null && zones.length == 5) {
            for (final z in zones.skip(1)) {
              bounds.add(z.low ?? 0);
            }
          } else {
            final max = k.thresholds.maxHrBpm?.value ?? 190;
            for (final p in const [0.6, 0.7, 0.8, 0.9]) {
              bounds.add(roundHalfEven(max * p));
            }
          }
        }
        bounds[zone - 2] = value;
        await _put(kind, k.method, k.thresholds, bounds);
    }
  }

  Future<void> accept(String id) async {
    await ref
        .read(apiProvider)
        .acceptZoneSuggestion(
          id,
          api.AcceptZoneSuggestionRequest(effectiveFrom: _today),
        );
    await _refresh();
  }

  Future<void> dismiss(String id) async {
    await ref.read(apiProvider).dismissZoneSuggestion(id);
    await _refresh();
  }

  Future<void> setUpdateFromGarmin(bool on) async {
    await ref
        .read(apiProvider)
        .putZonePreferences(api.ZonePreferences(updateFromGarmin: on));
    await _refresh();
  }
}
