/// What the run and ride detail screens show (the run-detail and ride-detail cards). One view covers both: each
/// section is left out when its value is null or empty, so a run without GPS has no map and a ride without power no
/// power chart. `enduranceView` (endurance_data.dart) builds it from the server's answers; the golden tests build it
/// from the cards' invented data.
///
/// Plots are given in their own unit square: x from 0 (the start) to 1 (the end), y from 0 (the bottom of the plot)
/// to 1 (its top). The server's values are scaled into it by the builder, so the screen only draws.
library;

import 'dart:ui' show Offset;

import 'workout_view.dart';

/// A label on a plot's y axis, [at] from 0 (the bottom) to 1 (the top).
typedef PlotTick = ({double at, String label});

/// What the route is coloured by.
enum RouteMode { heartRate, pace, elevation }

/// The GPS route of a run or ride, on a 358 × 244 map, north up.
class EnduranceMapView {
  const EnduranceMapView({
    required this.points,
    this.heartRateZones,
    this.paceZones,
    this.shades,
    this.markers = const [],
    this.lowLabel,
    this.highLabel,
  });

  /// x and y from 0 to 1 across the map.
  final List<Offset> points;

  /// The heart rate zone of each stretch between two points (one fewer than the points), 0 where it has none.
  final List<int>? heartRateZones;
  final List<int>? paceZones;

  /// The elevation of each stretch, 0 (the lowest) to 1 (the highest).
  final List<double>? shades;

  /// Where each whole kilometre or mile was reached: 1, 2, 3…
  final List<Offset> markers;

  /// The elevation legend: "Low 14 m", "High 38 m".
  final String? lowLabel;
  final String? highLabel;

  /// The modes this route can be coloured by, heart rate first.
  List<RouteMode> get modes => [
    if (heartRateZones != null) RouteMode.heartRate,
    if (paceZones != null) RouteMode.pace,
    if (shades != null) RouteMode.elevation,
  ];
}

/// How a time chart's line is drawn.
enum SeriesStyle {
  /// Each stretch in the colour of its heart rate zone, over the zones' bands.
  heartRate,

  /// In `sleep`.
  pace,

  /// In `ink-muted`, filled down to the bottom.
  elevation,

  /// In `fat`.
  cadence,
}

/// A zone's band behind the heart rate line: its zone, and its bottom and top from 0 to 1.
typedef ZoneBand = ({int zone, double low, double high});

/// A chart over the workout's time: its overline and note, its gridlines, and 0:00, the middle and the end under it.
class SeriesChartView {
  const SeriesChartView({
    required this.title,
    required this.style,
    required this.line,
    required this.ticks,
    required this.middle,
    required this.end,
    this.note,
    this.zones,
    this.bands = const [],
    this.height = 140,
  });

  final String title;

  /// "avg 158 · max 174".
  final String? note;
  final SeriesStyle style;

  /// The line's stretches: a gap in the recording splits it.
  final List<List<Offset>> line;

  /// For [SeriesStyle.heartRate], the zone of each segment of each stretch.
  final List<List<int>>? zones;
  final List<ZoneBand> bands;
  final List<PlotTick> ticks;

  /// "24 min", "47:41".
  final String middle;
  final String end;
  final double height;
}

/// One of the figures: its value over its label, in a zone's colour or `strain`.
class EnduranceTile {
  const EnduranceTile(this.value, this.label, {this.zone, this.strain = false});

  final String value;
  final String label;
  final int? zone;
  final bool strain;
}

/// The ride's power as bars coloured by power zone, its heart rate as a line over them, and the FTP dashed.
class PowerChartView {
  const PowerChartView({
    required this.bars,
    required this.zones,
    required this.ticks,
    required this.middle,
    required this.end,
    this.heartRate = const [],
    this.ftp,
    this.ftpLabel,
    this.badge,
    this.device,
  });

  /// Each bar's height, 0 to 1, in time order.
  final List<double> bars;
  final List<int> zones;

  /// The heart rate, x and y from 0 to 1.
  final List<List<Offset>> heartRate;

  /// The FTP's height, 0 to 1, and its label: "FTP 285".
  final double? ftp;
  final String? ftpLabel;
  final List<PlotTick> ticks;
  final String middle;
  final String end;

  /// "Indoor · no GPS".
  final String? badge;

  /// "Smart trainer · power from trainer".
  final String? device;
}

/// One split: its number, pace and bar (0 to 1), heart rate in its zone's colour, elevation change and cadence.
class RunSplitView {
  const RunSplitView({
    required this.label,
    required this.pace,
    required this.share,
    required this.heartRate,
    required this.elevation,
    required this.cadence,
    this.zone,
  });

  final String label;
  final String pace;
  final double share;
  final String heartRate;
  final int? zone;
  final String elevation;
  final String cadence;
}

/// The splits, with what each covers: "per km".
class RunSplitsView {
  const RunSplitsView({required this.rows, this.note, this.unit = 'KM'});

  final List<RunSplitView> rows;
  final String? note;
  final String unit;
}

/// One work interval of a structured ride: its average power and bar, its share of FTP, its heart rate (average and
/// max) and cadence.
class IntervalView {
  const IntervalView({
    required this.number,
    required this.power,
    required this.share,
    required this.zone,
    required this.ftp,
    required this.heartRate,
    required this.maxHeartRate,
    required this.cadence,
  });

  final int number;

  /// "312 W".
  final String power;
  final double share;
  final int zone;

  /// "109%".
  final String ftp;
  final String heartRate;
  final String maxHeartRate;
  final String cadence;
}

class IntervalsView {
  const IntervalsView({required this.rows, this.summary, this.note});

  /// "5 × 4 min · 3 min easy".
  final String? summary;
  final List<IntervalView> rows;
  final String? note;
}

/// The best power held for 5 s, 30 s, 1, 5, 10, 20 and 60 min, against the 90-day best.
class PowerCurveView {
  const PowerCurveView({
    required this.labels,
    required this.ride,
    required this.ticks,
    this.best,
    this.mark,
    this.markLabel,
    this.note,
  });

  /// The durations' labels, evenly spaced: "5s", "30s", "1m"….
  final List<String> labels;

  /// This ride's best at each duration, 0 to 1 up the plot; null where the ride was shorter.
  final List<double?> ride;

  /// The 90-day best, dashed.
  final List<double?>? best;
  final List<PlotTick> ticks;

  /// The duration marked on this ride's line, and its label: "331 W · 90-day best".
  final int? mark;
  final String? markLabel;
  final String? note;
}

/// A suggestion to review a threshold: "Your FTP may be higher".
class ThresholdHintView {
  const ThresholdHintView({required this.title, required this.message});

  final String title;
  final String message;
}

/// Heart rate at the stop, and how far it fell one and two minutes later.
class RecoveryView {
  const RecoveryView({
    required this.curve,
    required this.labels,
    required this.message,
    this.badge,
    this.badgeTone = Tone.high,
    this.trend,
  });

  /// The curve from the stop to two minutes, x and y from 0 to 1; its first, middle and last points are marked.
  final List<Offset> curve;

  /// "171", "−34", "−52".
  final List<String> labels;

  /// "+7 vs usual".
  final String? badge;
  final Tone badgeTone;
  final String message;

  /// The first minute's drop over the latest workouts, x and y from 0 to 1, the last one marked.
  final List<Offset>? trend;
}

/// A row of figures: its title and note at the left, its value at the right in [tone]'s colour.
class FigureRow {
  const FigureRow(this.title, this.value, {this.note, this.tone});

  final String title;
  final String? note;
  final String value;
  final FigureTone? tone;
}

/// The colour of a figure's value.
enum FigureTone { strain, good, mid, low }

/// A muscle the workout loaded and the readiness it lost.
typedef MuscleHitView = ({String name, String drop, bool heavy});

/// What the workout did: the muscles it loaded, then its strain, energy and fuel.
class EffectView {
  const EffectView({this.muscles = const [], this.note, this.rows = const []});

  final List<MuscleHitView> muscles;
  final String? note;
  final List<FigureRow> rows;
}

/// A run or ride detail screen's content.
class EnduranceView extends DetailView {
  const EnduranceView({
    required this.title,
    required this.sources,
    required this.meta,
    this.map,
    this.power,
    this.tiles = const [],
    this.charts = const [],
    this.zones = const [],
    this.intervals,
    this.splits,
    this.powerCurve,
    this.thresholdHint,
    this.recovery,
    this.performance = const [],
    this.dynamics = const [],
    this.dynamicsNote,
    this.effect,
  });

  final String title;
  final String sources;

  /// "Thursday 17 Dec · 6:42 am · 7 °C".
  final String meta;
  final EnduranceMapView? map;
  final PowerChartView? power;
  final List<EnduranceTile> tiles;
  final List<SeriesChartView> charts;

  /// The time in zones: power, heart rate, pace.
  final List<ZonesBlock> zones;
  final IntervalsView? intervals;
  final RunSplitsView? splits;
  final PowerCurveView? powerCurve;
  final ThresholdHintView? thresholdHint;
  final RecoveryView? recovery;
  final List<FigureRow> performance;

  /// Running dynamics as tiles.
  final List<EnduranceTile> dynamics;

  /// "from HRM-Pro".
  final String? dynamicsNote;
  final EffectView? effect;
}
