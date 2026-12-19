// The routines screens against their design cards, with the cards' invented data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api.g.dart';
import 'package:pulse/routines/exercise_muscles_screen.dart';
import 'package:pulse/routines/routine_edit_screen.dart';
import 'package:pulse/routines/routines_screen.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

Widget _scoped(Widget screen) => ProviderScope(child: screen);

void main() {
  testDesignCard(
    'routines',
    (state) => _scoped(
      RoutinesScreen(
        routines: state.state == 'empty' ? const [] : sampleRoutines,
        rotation: const RoutinesRotation(
          program: ['r-push-a', 'r-pull-b', 'r-legs-a', 'r-upper-c'],
          next: 'r-legs-a',
          lastDone: {
            'r-push-a': '3 days ago',
            'r-pull-b': '5 days ago',
            'r-legs-a': 'Wednesday',
            'r-upper-c': '10 days ago',
            'r-full-body': '9 Nov',
          },
        ),
      ),
    ),
  );

  testDesignCard(
    'routine-edit',
    (state) => _scoped(
      RoutineEditScreen(
        initial: samplePullB(unmapped: state.state == 'unmapped'),
        rotation: (inRotation: true, where: 'After Push A, before Legs A'),
      ),
    ),
  );

  testDesignCard(
    'exercise-muscles',
    (state) => _scoped(
      ExerciseMusclesScreen(
        back: 'Pull B',
        name: 'Meadows row',
        muscles: [
          p(Muscle.upperBack),
          p(Muscle.lats),
          s(Muscle.rearDelts),
          s(Muscle.biceps),
        ],
        exercises: sampleCatalogue,
      ),
    ),
  );
}
