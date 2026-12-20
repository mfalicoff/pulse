// The routines screens' behaviour: the maths behind them, and adding, editing, mapping and deleting against an
// in-memory server. Every routine and exercise is invented.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/routines/muscles.dart';
import 'package:pulse/routines/routes.dart';
import 'package:pulse/routines/routine_edit_screen.dart';
import 'package:pulse/routines/routines_data.dart';
import 'package:pulse/routines/routines_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/time_zone.dart';

import '../support/time_zone.dart';
import 'fake_routines_api.dart';
import 'samples.dart';

/// The routines routes on [server], opened at [location], on a phone tall enough for the whole edit screen.
Future<GoRouter> pumpRoutines(
  WidgetTester tester,
  FakeRoutinesTransport server, {
  String location = RoutineRoutes.list,
}) async {
  tester.view
    ..physicalSize = const Size(390, 2000)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(path: '/', builder: (context, state) => const Scaffold()),
      routinesRoute(),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiProvider.overrideWithValue(PulseApi(server)),
        clockProvider.overrideWithValue(() => now),
        timeZoneProvider.overrideWithValue(const FixedTimeZone(zone)),
      ],
      child: MaterialApp.router(
        theme: pulseTheme(Brightness.dark),
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

/// The day the tests run on: Saturday 19 December 2026.
final now = DateTime(2026, 12, 19, 9);

/// The phone's time zone in these tests (invented).
const zone = 'America/Toronto';

/// [r] at [position] in the rotation, last done on [lastDone].
Routine placed(Routine r, int? position, [String? lastDone]) => Routine(
  id: r.id,
  name: r.name,
  usualMinutes: r.usualMinutes,
  rotationPosition: position,
  lastDoneOn: lastDone,
  exercises: r.exercises,
  createdAt: r.createdAt,
  updatedAt: r.updatedAt,
);

/// The sample routines with Push A, Pull B, Legs A and Upper C in the rotation, as the routines card has them.
List<Routine> rotatedRoutines() => [
  placed(sampleRoutines[0], 1, '2026-12-16'),
  placed(sampleRoutines[1], 2, '2026-12-14'),
  placed(sampleRoutines[2], 3, '2026-12-18'),
  placed(sampleRoutines[3], 4),
  placed(sampleRoutines[4], null, '2026-11-09'),
];

Map<String, dynamic> lastBody(FakeRoutinesTransport server, String method) =>
    server.requests.lastWhere((r) => r.method == method).body!
        as Map<String, dynamic>;

void main() {
  test('an exercise keeps its own RIR when the routine is saved again', () {
    final own = RoutineExercise.fromJson({
      ...ex('Face pull', 3, 15, const []).toJson(),
      'rir': 1,
    });
    expect(DraftExercise.of(own).toRequest().rir, 1);
    expect(DraftExercise.of(ex('Dip', 3, 8, const [])).toRequest().rir, null);
  });

  group('the maths', () {
    test('hard sets weigh each muscle by its role, busiest first', () {
      final sets = hardSets([
        for (final e in samplePullB().exercises)
          (sets: e.sets, muscles: e.muscles),
      ]);
      expect(sets.map((s) => (muscleName(s.$1), s.$2)), [
        ('Upper back', 12.0),
        ('Lats', 11.0),
        ('Biceps', 8.5),
        ('Rear delts', 5.0),
        ('Forearms', 1.5),
      ]);
    });

    test('a routine lists the muscles with at least half the top sets', () {
      expect(sampleRoutines.map(routineMuscles), [
        'Chest · Front delts · Triceps',
        'Lats · Upper back · Biceps',
        'Quads · Glutes · Hamstrings · Calves',
        'Chest · Upper back · Side delts',
        'Quads · Chest · Lats',
      ]);
    });

    test('numbers and sets read as the cards write them', () {
      expect([12.0, 8.5, 0.75].map(formatSets), ['12', '8.5', '0.75']);
      expect(setsAndReps(4, 6, 6), '4 × 6');
      expect(setsAndReps(3, 8, 12), '3 × 8–12');
      expect(routineSummary(sampleRoutines.first), '5 exercises · 50 min');
    });

    test('when a routine was last done reads as the list says it', () {
      expect(lastDoneWords('2026-12-19', now), 'Today');
      expect(lastDoneWords('2026-12-18', now), 'Yesterday');
      expect(lastDoneWords('2026-12-16', now), '3 days ago');
      expect(lastDoneWords('2026-12-06', now), '13 days ago');
      expect(lastDoneWords('2026-12-05', now), '5 Dec');
      expect(lastDoneWords('2025-11-09', now), '9 Nov 2025');
    });

    test("a routine's place in the rotation reads between its neighbours", () {
      const others = ['Push A', 'Legs A', 'Upper C'];
      String where(int? at, {bool on = true}) =>
          rotationWhere(others: others, position: at, inRotation: on);
      expect(where(1), 'After Push A, before Legs A');
      expect(where(0), 'After Upper C, before Push A');
      expect(where(null), 'After Upper C, before Push A', reason: 'joins last');
      expect(where(1, on: false), 'Not in the rotation');
      expect(
        rotationWhere(others: const [], position: null, inRotation: true),
        'The only routine in it',
      );
      expect(
        rotationWhere(others: const ['Push A'], position: 0, inRotation: true),
        'Alternates with Push A',
      );
      final row = rotationRowOf(rotatedRoutines(), 'r-pull-b');
      expect(row.others, ['Push A', 'Legs A', 'Upper C']);
      expect(row.position, 1);
      expect(rotationRowOf(rotatedRoutines(), 'r-full-body').position, isNull);
    });

    test("the server's list becomes the rotation the screen draws", () {
      final rotation = RoutinesRotation.of(
        RoutineList(routines: rotatedRoutines(), nextRoutineId: 'r-legs-a'),
        now,
      );
      expect(rotation.program, [
        'r-push-a',
        'r-pull-b',
        'r-legs-a',
        'r-upper-c',
      ]);
      expect(rotation.next, 'r-legs-a');
      expect(rotation.lastDone, {
        'r-push-a': '3 days ago',
        'r-pull-b': '5 days ago',
        'r-legs-a': 'Yesterday',
        'r-full-body': '9 Nov',
      });
    });

    test('the banner names every unmapped exercise and where it is', () {
      final routines = [
        ...sampleRoutines,
        routine('r-x', 'Push B', null, [ex('Meadows row', 3, 10, const [])]),
        routine('r-y', 'Arms', null, [ex('Spider curl', 3, 10, const [])]),
      ];
      final unmapped = unmappedExercises(routines);
      expect(unmappedTitle(unmapped.length), '2 exercises have no muscles yet');
      expect(
        unmappedMessage(unmapped),
        'Meadows row in Pull B and Push B and Spider curl in Arms. Until '
        "they're mapped, their sets don't count toward readiness.",
      );
    });
  });

  testWidgets('the list shows the routines, and one opens its editor', (
    tester,
  ) async {
    final server = FakeRoutinesTransport(
      routines: sampleRoutines,
      exercises: sampleCatalogue,
    );
    await pumpRoutines(tester, server);
    expect(find.text('1 exercise has no muscles yet'), findsOneWidget);
    expect(find.text('1 to map'), findsOneWidget);
    // No rotation: one card, no program sections.
    expect(find.text('PROGRAM · IN ROTATION'), findsNothing);
    expect(find.text('OTHER ROUTINES'), findsNothing);

    await tester.tap(find.text('Legs A'));
    await tester.pumpAndSettle();
    expect(find.text('Back squat'), findsOneWidget);
    expect(find.text('Delete routine'), findsOneWidget);
  });

  testWidgets('the rotation, the next routine and when each was last done', (
    tester,
  ) async {
    final server = FakeRoutinesTransport(
      routines: rotatedRoutines(),
      exercises: sampleCatalogue,
    )..nextRoutineId = 'r-legs-a';
    await pumpRoutines(tester, server);
    expect(server.requests.first.query, {'time_zone': zone});
    expect(find.text('PROGRAM · IN ROTATION'), findsOneWidget);
    expect(find.text('OTHER ROUTINES'), findsOneWidget);
    expect(find.text('Next'), findsOneWidget);
    expect(find.text('5 exercises · 50 min · 3 days ago'), findsOneWidget);
    expect(find.text('4 exercises · 60 min · Yesterday'), findsOneWidget);
    expect(find.text('6 exercises · 50 min'), findsOneWidget);
    expect(find.text('4 exercises · 40 min · 9 Nov'), findsOneWidget);
    // In the rotation's order, not by name: Push A, Pull B, Legs A, Upper C, then Full body.
    final rows = [
      'Push A',
      'Pull B',
      'Legs A',
      'Upper C',
      'Full body',
    ].map((name) => tester.getTopLeft(find.text(name)).dy).toList();
    expect(rows, [...rows]..sort());
  });

  testWidgets('a routine goes in and out of the rotation', (tester) async {
    final server = FakeRoutinesTransport(
      routines: rotatedRoutines(),
      exercises: sampleCatalogue,
    );
    await pumpRoutines(
      tester,
      server,
      location: RoutineRoutes.edit('r-pull-b'),
    );
    expect(find.text('In the rotation'), findsWidgets);
    expect(find.text('After Push A, before Legs A'), findsOneWidget);

    // Saving without touching the switch leaves the rotation as it is.
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    expect(lastBody(server, 'PUT').containsKey('in_rotation'), isFalse);

    // Taken out: the others close up.
    await tester.tap(find.text('Pull B'));
    await tester.pumpAndSettle();
    await tester.tap(find.bySemanticsLabel('In the rotation').last);
    await tester.pumpAndSettle();
    expect(find.text('Not in the rotation'), findsOneWidget);
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    expect(lastBody(server, 'PUT')['in_rotation'], false);
    expect(server.routines[1].rotationPosition, isNull);
    expect(server.routines[2].rotationPosition, 2, reason: 'Legs A moved up');

    // Put back in: it goes last.
    await tester.tap(find.text('Pull B'));
    await tester.pumpAndSettle();
    await tester.tap(find.bySemanticsLabel('In the rotation').last);
    await tester.pumpAndSettle();
    expect(find.text('After Upper C, before Push A'), findsOneWidget);
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    expect(lastBody(server, 'PUT')['in_rotation'], true);
    expect(server.routines[1].rotationPosition, 4);
  });

  testWidgets('an empty account offers its first routine', (tester) async {
    await pumpRoutines(tester, FakeRoutinesTransport());
    expect(find.text('No routines yet'), findsOneWidget);
    await tester.tap(find.text('Add your first routine'));
    await tester.pumpAndSettle();
    expect(find.text('New routine'), findsOneWidget);
  });

  testWidgets('a list that fails to load says so and tries again', (
    tester,
  ) async {
    final server = FakeRoutinesTransport(routines: sampleRoutines)
      ..offline = true;
    await pumpRoutines(tester, server);
    expect(find.text("Couldn't load your routines"), findsOneWidget);
    server.offline = false;
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.text('Push A'), findsOneWidget);
  });

  testWidgets('a new routine is built from the catalogue and a new name', (
    tester,
  ) async {
    final server = FakeRoutinesTransport(exercises: sampleCatalogue);
    await pumpRoutines(tester, server, location: RoutineRoutes.create);
    expect(find.text('Delete routine'), findsNothing);

    await tester.enterText(find.byType(TextField), 'Pull C');
    await tester.tap(find.text('Add exercise'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'bench');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Barbell bench press'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Add exercise'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'Seal row');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Add “Seal row”'));
    await tester.pumpAndSettle();
    expect(find.text('Muscles not set · tap to map'), findsOneWidget);
    expect(
      find.text("Seal row isn't counted until its muscles are set."),
      findsOneWidget,
    );

    // 3 × 10 to start; the sheet makes it 4 × 8–10.
    await tester.tap(find.text('3 × 10').first);
    await tester.pumpAndSettle();
    Finder inSheet(String label) => find.descendant(
      of: find.byType(BottomSheet),
      matching: find.bySemanticsLabel(label),
    );
    await tester.tap(inSheet('More').first);
    await tester.tap(inSheet('Less').at(1));
    await tester.tap(inSheet('Less').at(1));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Done'));
    await tester.pumpAndSettle();
    expect(find.text('4 × 8–10'), findsOneWidget);

    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    expect(lastBody(server, 'POST'), {
      'name': 'Pull C',
      'usual_minutes': 60,
      'exercises': [
        {
          'name': 'Barbell bench press',
          'exercise_id': 'barbell_bench_press',
          'sets': 4,
          'reps_min': 8,
          'reps_max': 10,
        },
        {'name': 'Seal row', 'sets': 3, 'reps_min': 10, 'reps_max': 10},
      ],
    });
    // Back on the list, which shows the new routine.
    expect(find.text('Routines'), findsOneWidget);
    expect(find.text('Pull C'), findsOneWidget);
  });

  testWidgets('a taken name is said on the field', (tester) async {
    final server = FakeRoutinesTransport(
      routines: sampleRoutines,
      exercises: sampleCatalogue,
    );
    await pumpRoutines(
      tester,
      server,
      location: RoutineRoutes.edit('r-legs-a'),
    );
    await tester.enterText(find.byType(TextField), 'push a');
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    expect(
      find.text('You already have a routine with this name.'),
      findsOneWidget,
    );
  });

  testWidgets('mapping an exercise saves its muscles once, for every routine', (
    tester,
  ) async {
    final server = FakeRoutinesTransport(
      routines: sampleRoutines,
      exercises: sampleCatalogue,
    );
    await pumpRoutines(
      tester,
      server,
      location: RoutineRoutes.edit('r-pull-b'),
    );
    await tester.tap(find.text('Meadows row'));
    await tester.pumpAndSettle();
    expect(find.text('For example, one-arm dumbbell row'), findsOneWidget);
    // Nothing primary yet: nothing to save.
    final save = find.text('Save muscles');
    await tester.tap(save);
    await tester.pumpAndSettle();
    expect(save, findsOneWidget);

    await tester.tap(find.text('Upper back'));
    await tester.tap(find.text('Lats'));
    await tester.pumpAndSettle();
    await tester.tap(find.bySemanticsLabel('Lats Primary'));
    await tester.tap(find.text('Biceps'));
    await tester.pumpAndSettle();
    await tester.tap(find.bySemanticsLabel('Remove Biceps'));
    await tester.pumpAndSettle();
    await tester.tap(save);
    await tester.pumpAndSettle();
    expect(lastBody(server, 'POST'), {
      'name': 'Meadows row',
      'muscles': [
        {'muscle': 'upper_back', 'role': 'primary'},
        {'muscle': 'lats', 'role': 'primary'},
      ],
    });

    // Back on Pull B, the row has its muscles and the note is gone.
    expect(find.text('Upper back · Lats'), findsOneWidget);
    expect(find.textContaining("isn't counted"), findsNothing);
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    final meadows = (lastBody(server, 'PUT')['exercises'] as List)[2];
    expect(meadows['exercise_id'], server.exercises.last.id);
  });

  testWidgets('"same as" maps an exercise to one Pulse knows', (tester) async {
    final server = FakeRoutinesTransport(
      routines: sampleRoutines,
      exercises: sampleCatalogue,
    );
    await pumpRoutines(
      tester,
      server,
      location: RoutineRoutes.edit('r-pull-b'),
    );
    await tester.tap(find.text('Meadows row'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Same as an exercise Pulse knows'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('One-arm dumbbell row'));
    await tester.pumpAndSettle();
    expect(lastBody(server, 'POST'), {
      'name': 'Meadows row',
      'same_as': 'one_arm_dumbbell_row',
    });
    expect(find.text('Pull B'), findsWidgets);
    expect(find.text('Lats · Upper back · Biceps'), findsOneWidget);
  });

  testWidgets('dragging the handle reorders the exercises', (tester) async {
    final server = FakeRoutinesTransport(
      routines: [samplePullB()],
      exercises: sampleCatalogue,
    );
    await pumpRoutines(
      tester,
      server,
      location: RoutineRoutes.edit('r-pull-b'),
    );
    final handle = find.bySemanticsLabel('Reorder Weighted pull-up');
    // Past half the next row (the test font makes rows taller than the app's), but not half the one after.
    final next = tester
        .getSize(
          find
              .ancestor(
                of: find.text('Chest-supported row'),
                matching: find.byType(Transform),
              )
              .first,
        )
        .height;
    final gesture = await tester.startGesture(tester.getCenter(handle));
    for (var i = 0; i < (next * 0.75 / 5).ceil(); i++) {
      await gesture.moveBy(const Offset(0, 5));
      await tester.pump();
    }
    await gesture.up();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save routine'));
    await tester.pumpAndSettle();
    final names = [
      for (final e in lastBody(server, 'PUT')['exercises'] as List) e['name'],
    ];
    expect(names.take(2), ['Chest-supported row', 'Weighted pull-up']);
  });

  testWidgets('removing an exercise and deleting the routine', (tester) async {
    final server = FakeRoutinesTransport(
      routines: sampleRoutines,
      exercises: sampleCatalogue,
    );
    await pumpRoutines(tester, server);
    await tester.tap(find.text('Legs A'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('3 × 15'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove from routine'));
    await tester.pumpAndSettle();
    expect(find.text('Calf raise'), findsNothing);

    await tester.tap(find.text('Delete routine'));
    await tester.pumpAndSettle();
    expect(find.text('Delete Legs A?'), findsOneWidget);
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(server.routines.map((r) => r.name), isNot(contains('Legs A')));
    expect(find.text('Routines'), findsOneWidget);
    expect(find.text('Legs A'), findsNothing);
  });
}
