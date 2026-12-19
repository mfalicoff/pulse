/// The muscles of the fatigue model as the routines screens name them, and the hard sets a routine gives each.
library;

import '../api/api.g.dart';

/// How the screens name [muscle]: "Upper back", "Front delts".
String muscleName(Muscle muscle) => switch (muscle) {
  Muscle.chest => 'Chest',
  Muscle.frontDelts => 'Front delts',
  Muscle.sideDelts => 'Side delts',
  Muscle.rearDelts => 'Rear delts',
  Muscle.biceps => 'Biceps',
  Muscle.triceps => 'Triceps',
  Muscle.forearms => 'Forearms',
  Muscle.lats => 'Lats',
  Muscle.upperBack => 'Upper back',
  Muscle.lowerBack => 'Lower back',
  Muscle.abs => 'Abs',
  Muscle.glutes => 'Glutes',
  Muscle.quads => 'Quads',
  Muscle.hamstrings => 'Hamstrings',
  Muscle.adductors => 'Adductors',
  Muscle.calves => 'Calves',
};

/// The muscle picker's groups, in the exercise-muscles card's order.
const muscleGroups = <(String, List<Muscle>)>[
  (
    'Upper body',
    [
      Muscle.chest,
      Muscle.frontDelts,
      Muscle.sideDelts,
      Muscle.rearDelts,
      Muscle.upperBack,
      Muscle.lats,
      Muscle.biceps,
      Muscle.triceps,
      Muscle.forearms,
    ],
  ),
  ('Core', [Muscle.abs, Muscle.lowerBack]),
  (
    'Lower body',
    [
      Muscle.glutes,
      Muscle.quads,
      Muscle.hamstrings,
      Muscle.adductors,
      Muscle.calves,
    ],
  ),
];

/// The fatigue model's weight for [role]: a primary muscle counts a full set, a secondary one half, a stabiliser a
/// quarter (`docs/pulse/scoring.md`, "Muscle readiness").
double roleWeight(MuscleRole role) => switch (role) {
  MuscleRole.primary => 1,
  MuscleRole.secondary => 0.5,
  MuscleRole.stabiliser => 0.25,
};

/// The muscles an exercise works, as its row's second line: "Lats · Biceps · Upper back".
String musclesLine(Iterable<MuscleLoad> muscles) =>
    muscles.map((m) => muscleName(m.muscle)).join(' · ');

/// One exercise's part in a routine's hard sets: its template sets and the muscles it works. Unmapped exercises have
/// no muscles and count for nothing.
typedef SetsOnMuscles = ({int sets, List<MuscleLoad> muscles});

/// The hard sets per session each muscle gets from [exercises]: every template set counts as a hard set (at an
/// assumed RIR of 2), weighted by the muscle's role. Muscles with the most first; a tie keeps the order the muscles
/// first appear in.
List<(Muscle, double)> hardSets(Iterable<SetsOnMuscles> exercises) {
  final totals = <Muscle, double>{};
  for (final e in exercises) {
    for (final m in e.muscles) {
      totals[m.muscle] = (totals[m.muscle] ?? 0) + e.sets * m.weight;
    }
  }
  final order = totals.keys.toList();
  final entries = [
    for (final MapEntry(:key, :value) in totals.entries)
      if (value > 0) (key, value),
  ];
  // List.sort isn't stable; break ties by first appearance.
  entries.sort((a, b) {
    final byValue = b.$2.compareTo(a.$2);
    return byValue != 0
        ? byValue
        : order.indexOf(a.$1).compareTo(order.indexOf(b.$1));
  });
  return entries;
}

/// The muscles a routine mostly trains, for its row in the routines list: those with at least half the hard sets of
/// the busiest one, at most four.
List<Muscle> mainMuscles(Iterable<SetsOnMuscles> exercises) {
  final sets = hardSets(exercises);
  if (sets.isEmpty) return const [];
  final top = sets.first.$2;
  return [
    for (final (muscle, value) in sets)
      if (value >= top / 2) muscle,
  ].take(4).toList();
}

/// A number of hard sets as the screens show it: "12", "8.5", "0.75".
String formatSets(double value) {
  if (value == value.roundToDouble()) return value.round().toString();
  final one = value.toStringAsFixed(1);
  if (double.parse(one) == value) return one;
  return value.toStringAsFixed(2);
}

/// Template sets and reps as the routine-edit card writes them: "4 × 6", or "3 × 8–12" for a range.
String setsAndReps(int sets, int repsMin, int repsMax) =>
    repsMax == repsMin ? '$sets × $repsMin' : '$sets × $repsMin–$repsMax';
