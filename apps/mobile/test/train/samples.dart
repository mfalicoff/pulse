// The train and log-routine cards' invented data, as the screens' views.
import 'package:pulse/api/api.g.dart';
import 'package:pulse/train/train_data.dart';

MuscleReading _m(Muscle muscle, int readiness, [String? line]) =>
    MuscleReading(muscle, readiness, bandOf(readiness.toDouble()), line: line);

/// The train card: upper body ready, legs recovering.
const sampleTrainLines = <Muscle, String>{
  Muscle.glutes: 'Wed · 9 sets · ready Sun',
  Muscle.quads: 'Wed · 10 sets · ready Sun',
  Muscle.hamstrings: 'Wed · 6 sets · ready Sat',
  Muscle.adductors: 'Wed · 4 sets · ready Sat',
  Muscle.lowerBack: 'Wed · RDL · ready Tomorrow',
  Muscle.calves: 'Run Thu · ready Tomorrow',
  Muscle.frontDelts: 'Tue · 6 sets · ready Tomorrow',
  Muscle.triceps: 'Tue · 6 sets · ready Tonight',
  Muscle.chest: 'Tue · 10 sets · ready Tonight',
  Muscle.lats: 'Mon · 8 sets · Ready',
  Muscle.biceps: 'Mon · 6 sets · Ready',
  Muscle.upperBack: 'Mon · 8 sets · Ready',
};

final sampleTrain = TrainView(
  muscles: [
    _m(Muscle.glutes, 29, sampleTrainLines[Muscle.glutes]),
    _m(Muscle.quads, 31, sampleTrainLines[Muscle.quads]),
    _m(Muscle.hamstrings, 36, sampleTrainLines[Muscle.hamstrings]),
    _m(Muscle.adductors, 48, sampleTrainLines[Muscle.adductors]),
    _m(Muscle.lowerBack, 58, sampleTrainLines[Muscle.lowerBack]),
    _m(Muscle.calves, 62, sampleTrainLines[Muscle.calves]),
    _m(Muscle.frontDelts, 66, sampleTrainLines[Muscle.frontDelts]),
    _m(Muscle.triceps, 70, sampleTrainLines[Muscle.triceps]),
    _m(Muscle.chest, 74, sampleTrainLines[Muscle.chest]),
    _m(Muscle.lats, 88, sampleTrainLines[Muscle.lats]),
    _m(Muscle.biceps, 90, sampleTrainLines[Muscle.biceps]),
    _m(Muscle.upperBack, 92, sampleTrainLines[Muscle.upperBack]),
    // Trained more than two weeks ago: on the map, not in the list.
    _m(Muscle.rearDelts, 96),
    _m(Muscle.sideDelts, 97),
    _m(Muscle.forearms, 98),
    _m(Muscle.abs, 99),
  ],
  next: const NextRoutineView(
    id: 'r-pull-b',
    name: 'Pull B',
    strain: '7',
    note:
        'Back and biceps are fully recovered; legs need until Sunday. Keep it to 14 hard sets so tonight’s '
        'intervals stay sharp.',
    exercises: [
      ('Weighted pull-up', '4 × 6 · RIR 2'),
      ('Chest-supported row', '4 × 10 · RIR 2'),
      ('Face pull', '3 × 15 · RIR 1'),
      ('Incline curl', '3 × 12 · RIR 1'),
    ],
  ),
  weekly: const WeeklySetsView(
    groups: [
      ('Chest', 16),
      ('Back', 18),
      ('Shoulders', 11),
      ('Arms', 12),
      ('Quads', 10),
      ('Hams', 6),
      ('Glutes', 9),
    ],
    note: 'Hamstrings and shoulders are under the growth range; add 4 sets of each before Wednesday.',
  ),
  routineCount: 4,
);

/// The log-routine card: a Garmin strength session and four routines.
const sampleLogRoutine = LogRoutineView(
  sessionId: 'garmin:1001',
  source: 'Garmin',
  title: 'Strength training · 6:10–7:02 pm',
  detail: '52 min · avg HR 118 · 310 kcal',
  minutes: 52,
  options: [
    RoutineOption(
      id: 'r-pull-b',
      name: 'Pull B',
      sub: 'Last done 5 days ago · usual 55 min',
      tag: 'Likely',
      tagKind: RoutineTagKind.likely,
      usualMinutes: 55,
      scale: 95,
      exercises: [
        ('Weighted pull-up', '4 × 6'),
        ('Chest-supported row', '4 × 10'),
        ('Face pull', '3 × 15'),
        ('Incline curl', '3 × 12'),
      ],
      after: [
        AfterReading('Lats', 59, low: 50, high: 68),
        AfterReading('Upper back', 61, low: 52, high: 70),
        AfterReading('Biceps', 63, low: 54, high: 72),
      ],
    ),
    RoutineOption(
      id: 'r-push-a',
      name: 'Push A',
      sub: 'Last done 3 days ago · usual 50 min',
      tag: 'Also likely',
      tagKind: RoutineTagKind.alsoLikely,
      usualMinutes: 50,
      scale: 104,
      exercises: [
        ('Bench press', '4 × 6'),
        ('Overhead press', '3 × 8'),
        ('Cable fly', '3 × 12'),
        ('Triceps pushdown', '3 × 12'),
      ],
    ),
    RoutineOption(
      id: 'r-legs-a',
      name: 'Legs A',
      sub: 'Last done Wednesday · usual 60 min',
      tag: 'Legs not ready',
      tagKind: RoutineTagKind.warning,
      usualMinutes: 60,
      scale: 87,
      exercises: [
        ('Back squat', '4 × 5'),
        ('Romanian deadlift', '3 × 8'),
        ('Leg press', '3 × 12'),
        ('Calf raise', '4 × 12'),
      ],
      after: [
        AfterReading('Quads', 21, low: 12, high: 30),
        AfterReading('Glutes', 21, low: 12, high: 30),
        AfterReading('Hamstrings', 27, low: 18, high: 36),
      ],
    ),
    RoutineOption(
      id: 'r-full-body',
      name: 'Full body',
      sub: 'Travel routine · usual 40 min',
      tag: 'Rare',
      usualMinutes: 40,
      scale: 130,
    ),
  ],
);
