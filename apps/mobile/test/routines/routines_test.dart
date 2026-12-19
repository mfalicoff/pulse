// The routines screens' behaviour: the maths behind them, and adding, editing, mapping and deleting against an
// in-memory server. Every routine and exercise is invented.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/routines/muscles.dart';
import 'package:pulse/routines/routes.dart';
import 'package:pulse/routines/routines_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';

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
      overrides: [apiProvider.overrideWithValue(PulseApi(server))],
      child: MaterialApp.router(
        theme: pulseTheme(Brightness.dark),
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

Map<String, dynamic> lastBody(FakeRoutinesTransport server, String method) =>
    server.requests.lastWhere((r) => r.method == method).body!
        as Map<String, dynamic>;

void main() {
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
    // No rotation from the API yet: no program sections.
    expect(find.text('PROGRAM · IN ROTATION'), findsNothing);

    await tester.tap(find.text('Legs A'));
    await tester.pumpAndSettle();
    expect(find.text('Back squat'), findsOneWidget);
    expect(find.text('Delete routine'), findsOneWidget);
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
