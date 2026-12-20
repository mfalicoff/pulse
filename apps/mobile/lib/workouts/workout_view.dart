/// What the strength, walk or hike, swim and other workout detail screens show (the strength-detail, walk-detail,
/// swim-detail and other-detail cards). One view covers the four: each section is left out when its value is null or
/// empty, so a screen shows only what the workout has. `workoutView` (workout_data.dart) builds it from the server's
/// answers; the golden tests build it from the cards' invented data.
library;

import 'dart:ui' show Offset;

/// A colour from the readiness scale: `state-high`, `state-mid` or `state-low`.
enum Tone { high, mid, low }

/// One of the figures at the top: its value over its label, the strain in `strain`.
class StatTile {
  const StatTile(this.value, this.label, {this.strain = false});

  final String value;
  final String label;
  final bool strain;
}

/// The GPS route, its points with x and y from 0 to 1 across the 358 × 220 map, north up.
class RouteMapView {
  const RouteMapView(this.points);

  final List<Offset> points;
}

/// A chart's y-axis tick.
typedef ChartTick = ({double value, String label});

/// A line chart as the cards draw it, [height] points high on the card's 326-point width: the ticks' gridlines with
/// their labels at the left, the line from x 30 to the right edge, its plot from 8 points down to 22 above the
/// bottom, and [start] and [end] under it.
class ChartView {
  const ChartView({
    required this.min,
    required this.max,
    required this.ticks,
    required this.start,
    required this.end,
    required this.lines,
    this.height = 110,
    this.area = false,
    this.strain = true,
  });

  /// The values at the bottom and the top of the plot. A pace chart plots negative seconds, so faster is higher.
  final double min;
  final double max;
  final List<ChartTick> ticks;
  final String start;
  final String end;

  /// The line's stretches, each a list of points with x from 0 to 1 and y a value. A gap in the recording splits
  /// the line.
  final List<List<Offset>> lines;
  final double height;

  /// Whether the line is filled down to the bottom of the plot in `surface-2`, as the elevation is.
  final bool area;

  /// The line in `strain` (heart rate, pace), or in `ink-muted` (elevation).
  final bool strain;
}

/// A block of the charts card: a chart, or the time in zones.
sealed class WorkoutBlock {
  const WorkoutBlock();
}

/// A chart under its overline, with a note at the right: "avg 118 · max 152 bpm".
class ChartBlock extends WorkoutBlock {
  const ChartBlock({required this.title, required this.chart, this.note});

  final String title;
  final String? note;
  final ChartView chart;
}

/// One zone's row: "Z2", its range ("146–154 · aerobic"), the time in it and its share.
class ZoneRowView {
  const ZoneRowView({
    required this.number,
    required this.range,
    required this.time,
    required this.percent,
  });

  /// 1 to 5; the colour follows it.
  final int number;
  final String range;
  final String time;
  final int percent;
}

/// The time in zones under its overline, with a link to the zones at the right: "threshold 171 bpm ›".
class ZonesBlock extends WorkoutBlock {
  const ZonesBlock({required this.title, required this.rows, this.link});

  final String title;
  final String? link;
  final List<ZoneRowView> rows;
}

/// One exercise in the strength session's sets: "Weighted pull-up", "Template · RIR assumed 2", "4 × 6".
class ExerciseSetsView {
  const ExerciseSetsView(this.name, this.detail, this.sets);

  final String name;
  final String detail;
  final String sets;
}

/// A muscle the strength session loaded: its readiness now (with the range a template leaves) and its hard sets.
class MuscleLoadView {
  const MuscleLoadView({
    required this.name,
    required this.readiness,
    required this.tone,
    required this.sets,
    this.low,
    this.high,
  });

  final String name;

  /// 0–100.
  final int readiness;
  final int? low;
  final int? high;
  final Tone tone;

  /// "7.6".
  final String sets;
}

/// The strength session: its routine, or the prompt to pick one, then its sets and the muscle load.
class StrengthView {
  const StrengthView({
    required this.sessionId,
    this.routine,
    this.linkNote,
    this.pickNote,
    this.imported = false,
    this.exercises = const [],
    this.setsNote,
    this.muscles = const [],
    this.musclesNote,
  });

  /// The strength session's id, for Log a routine.
  final String sessionId;

  /// The routine's name; null when the session has none, which shows the prompt to pick one.
  final String? routine;

  /// How it was linked: "Linked by the session title".
  final String? linkNote;

  /// The prompt's text, when it has no routine.
  final String? pickNote;

  /// Its sets are real sets from a Workout Log import, not the routine's template.
  final bool imported;
  final List<ExerciseSetsView> exercises;
  final String? setsNote;
  final List<MuscleLoadView> muscles;
  final String? musclesNote;
}

/// One set of a pool swim: "Main", "8 × 100 m · 20 s rest", its time, pace and SWOLF.
class SwimSetView {
  const SwimSetView({
    required this.name,
    required this.detail,
    required this.time,
    required this.pace,
    required this.swolf,
    this.fastest = false,
  });

  final String name;
  final String detail;
  final String time;
  final String pace;
  final String swolf;

  /// The fastest set, its pace in `strain`.
  final bool fastest;
}

/// A pool swim's sets, with a note: "25 m pool · 80 lengths".
class SwimSetsView {
  const SwimSetsView({required this.rows, this.note});

  final String? note;
  final List<SwimSetView> rows;
}

/// One row of the splits: "0–2", its pace and its share of the bar, the elevation change and the heart rate.
class SplitRowView {
  const SplitRowView({
    required this.range,
    required this.pace,
    required this.share,
    required this.elevation,
    required this.heartRate,
  });

  final String range;
  final String pace;

  /// 0 to 1: the pace against the slowest split's.
  final double share;
  final String elevation;
  final String heartRate;
}

/// The splits, with what each covers ("per 2 km") and the distance column's heading ("KM").
class SplitsView {
  const SplitsView({required this.rows, this.note, this.unit = 'KM'});

  final String? note;
  final String unit;
  final List<SplitRowView> rows;
}

/// A muscle a cardio session loaded, by its readiness now.
typedef CardioMuscleView = ({String name, int readiness, Tone tone});

/// The muscles a cardio session loaded, with a note.
class CardioMusclesView {
  const CardioMusclesView({required this.rows, this.note});

  final List<CardioMuscleView> rows;
  final String? note;
}

/// The heart rate a swim recorded, which its load doesn't use.
class HeartRateNoteView {
  const HeartRateNoteView({required this.summary, required this.note});

  /// "avg 132 · max 158 bpm".
  final String summary;
  final String note;
}

/// The perceived effort, 1 to 10, of a session without heart rate.
class EffortView {
  const EffortView({required this.value, required this.name, this.note});

  final int value;

  /// "Moderate".
  final String name;

  /// "You could talk in full sentences most of the time."
  final String? note;
}

/// The training stress and strain the workout added, and what they came from.
class WorkoutLoadView {
  const WorkoutLoadView({required this.tss, required this.strain, this.note});

  /// "41".
  final String tss;

  /// "5.2".
  final String strain;
  final String? note;
}

/// What a workout detail screen shows: a [WorkoutView], or a run's or ride's `EnduranceView`.
abstract class DetailView {
  const DetailView();
}

/// A strength, walk or hike, swim or other workout detail screen's content.
class WorkoutView extends DetailView {
  const WorkoutView({
    required this.title,
    required this.sources,
    required this.meta,
    this.map,
    this.stats = const [],
    this.strength,
    this.swimSets,
    this.blocks = const [],
    this.splits,
    this.heartRateNote,
    this.cardioMuscles,
    this.effort,
    this.load,
    this.activityType,
  });

  final String title;

  /// "Garmin · MacroFactor".
  final String sources;

  /// "Friday 18 Dec · 6:10–7:02 pm".
  final String meta;
  final RouteMapView? map;
  final List<StatTile> stats;
  final StrengthView? strength;
  final SwimSetsView? swimSets;

  /// The charts card: charts and time in zones, a hairline between each.
  final List<WorkoutBlock> blocks;
  final SplitsView? splits;
  final HeartRateNoteView? heartRateNote;
  final CardioMusclesView? cardioMuscles;
  final EffortView? effort;
  final WorkoutLoadView? load;

  /// The activity type's name, for its row: "Climbing".
  final String? activityType;
}
