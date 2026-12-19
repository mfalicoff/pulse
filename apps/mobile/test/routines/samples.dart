// Invented routines and exercises for the routines screens' tests and goldens. Nothing here is anyone's real data.
import 'package:pulse/api/api.g.dart';

MuscleLoad p(Muscle m) =>
    MuscleLoad(muscle: m, role: MuscleRole.primary, weight: 1);
MuscleLoad s(Muscle m) =>
    MuscleLoad(muscle: m, role: MuscleRole.secondary, weight: 0.5);

RoutineExercise ex(
  String name,
  int sets,
  int reps,
  List<MuscleLoad> muscles, {
  String? id,
}) => RoutineExercise(
  name: name,
  mapped: muscles.isNotEmpty,
  exerciseId: muscles.isEmpty
      ? null
      : (id ?? name.toLowerCase().replaceAll(RegExp('[^a-z]+'), '_')),
  sets: sets,
  repsMin: reps,
  repsMax: reps,
  muscles: muscles,
);

final _at = DateTime.utc(2026, 11, 2, 9);

Routine routine(
  String id,
  String name,
  int? minutes,
  List<RoutineExercise> exercises,
) => Routine(
  id: id,
  name: name,
  usualMinutes: minutes,
  exercises: exercises,
  createdAt: _at,
  updatedAt: _at,
);

/// The routines card's list: four in the rotation and one outside it, with Meadows row unmapped in Pull B.
final sampleRoutines = [
  routine('r-push-a', 'Push A', 50, [
    ex('Bench press', 4, 8, [p(Muscle.chest)]),
    ex('Incline dumbbell press', 3, 10, [p(Muscle.chest)]),
    ex('Overhead press', 4, 8, [p(Muscle.frontDelts)]),
    ex('Triceps pushdown', 4, 12, [p(Muscle.triceps)]),
    ex('Lateral raise', 3, 15, [p(Muscle.sideDelts)]),
  ]),
  routine('r-pull-b', 'Pull B', 55, [
    ex('Weighted pull-up', 4, 6, [p(Muscle.lats)]),
    ex('Chest-supported row', 4, 10, [p(Muscle.upperBack)]),
    ex('Meadows row', 3, 10, const []),
    ex('Incline curl', 3, 12, [p(Muscle.biceps)]),
    ex('Face pull', 1, 15, [p(Muscle.rearDelts)]),
  ]),
  routine('r-legs-a', 'Legs A', 60, [
    ex('Back squat', 4, 6, [p(Muscle.quads)]),
    ex('Hip thrust', 4, 10, [p(Muscle.glutes)]),
    ex('Romanian deadlift', 3, 10, [p(Muscle.hamstrings)]),
    ex('Calf raise', 3, 15, [p(Muscle.calves)]),
  ]),
  routine('r-upper-c', 'Upper C', 50, [
    ex('Bench press', 4, 8, [p(Muscle.chest)]),
    ex('Barbell row', 4, 8, [p(Muscle.upperBack)]),
    ex('Lateral raise', 3, 15, [p(Muscle.sideDelts)]),
    ex('Hammer curl', 1, 12, [p(Muscle.biceps)]),
    ex('Triceps pushdown', 1, 12, [p(Muscle.triceps)]),
    ex('Wrist curl', 1, 15, [p(Muscle.forearms)]),
  ]),
  routine('r-full-body', 'Full body', 40, [
    ex('Leg press', 3, 12, [p(Muscle.quads)]),
    ex('Push-up', 3, 15, [p(Muscle.chest)]),
    ex('Lat pulldown', 3, 10, [p(Muscle.lats)]),
    ex('Plank', 1, 1, [p(Muscle.abs)]),
  ]),
];

/// Pull B as the routine-edit card shows it; Meadows row unmapped when [unmapped].
Routine samplePullB({bool unmapped = false}) =>
    routine('r-pull-b', 'Pull B', 55, [
      ex('Weighted pull-up', 4, 6, [
        p(Muscle.lats),
        p(Muscle.biceps),
        s(Muscle.upperBack),
      ]),
      ex('Chest-supported row', 4, 10, [
        p(Muscle.upperBack),
        p(Muscle.lats),
        s(Muscle.rearDelts),
      ]),
      ex(
        'Meadows row',
        3,
        10,
        unmapped
            ? const []
            : [p(Muscle.lats), p(Muscle.upperBack), s(Muscle.biceps)],
        id: 'custom-meadows',
      ),
      ex('Face pull', 3, 15, [p(Muscle.rearDelts), p(Muscle.upperBack)]),
      ex('Incline curl', 3, 12, [p(Muscle.biceps), s(Muscle.forearms)]),
    ]);

Exercise catalogueExercise(String id, String name, List<MuscleLoad> muscles) =>
    Exercise(
      id: id,
      name: name,
      source: ExerciseSource.catalogue,
      modifier: ExerciseModifier.standard,
      muscles: muscles,
    );

/// A few catalogue exercises.
final sampleCatalogue = [
  catalogueExercise('one_arm_dumbbell_row', 'One-arm dumbbell row', [
    p(Muscle.lats),
    p(Muscle.upperBack),
    s(Muscle.biceps),
  ]),
  catalogueExercise('barbell_bench_press', 'Barbell bench press', [
    p(Muscle.chest),
    s(Muscle.frontDelts),
    s(Muscle.triceps),
  ]),
  catalogueExercise('chest_supported_row', 'Chest-supported row', [
    p(Muscle.upperBack),
    p(Muscle.lats),
    s(Muscle.rearDelts),
  ]),
];
