// The strength, walk or hike, swim and other workout screens against their design cards, with the cards' invented
// data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:pulse/workouts/workout_screen.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

void main() {
  testDesignCard(
    'strength-detail',
    (state) => ProviderScope(
      child: WorkoutScreen(
        view: sampleStrength(state.state),
        onPickRoutine: (_) {},
        onZones: () {},
      ),
    ),
  );
  testDesignCard(
    'walk-detail',
    (state) => ProviderScope(
      child: WorkoutScreen(
        view: sampleWalk(gps: state.state == 'default'),
        mapBackdrop: const CardMapBackdrop('Ridge trail'),
        onZones: () {},
      ),
    ),
  );
  testDesignCard(
    'swim-detail',
    (state) => ProviderScope(
      child: WorkoutScreen(
        view: sampleSwim(pool: state.state == 'default'),
        mapBackdrop: const CardMapBackdrop('Lake'),
        onZones: () {},
      ),
    ),
  );
  testDesignCard(
    'other-detail',
    (state) => ProviderScope(
      child: WorkoutScreen(
        view: sampleOther(hr: state.state == 'default'),
        onZones: () {},
        onEffort: (_) {},
        onActivityType: () {},
      ),
    ),
  );
}
