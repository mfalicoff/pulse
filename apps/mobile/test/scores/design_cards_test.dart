// The Recovery, Strain and Sleep detail screens against their design cards, with the cards' invented data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:pulse/scores/recovery_screen.dart';
import 'package:pulse/scores/sleep_screen.dart';
import 'package:pulse/scores/strain_screen.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

void main() {
  testDesignCard(
    'recovery',
    (state) => ProviderScope(child: RecoveryScreen(view: sampleRecovery)),
  );
  testDesignCard(
    'strain',
    (state) => ProviderScope(child: StrainScreen(view: sampleStrain)),
  );
  testDesignCard(
    'sleep',
    (state) => ProviderScope(child: SleepScreen(view: sampleSleep)),
  );
}
