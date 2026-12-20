// The Train and Log a routine screens and the tab bar against their design cards, with the cards' invented data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/train/log_routine_screen.dart';
import 'package:pulse/train/train_screen.dart';
import 'package:pulse/widgets/pulse_tab_bar.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

void main() {
  testDesignCard(
    'train',
    (state) => ProviderScope(child: TrainScreen(view: sampleTrain)),
  );

  testDesignCard(
    'log-routine',
    (state) => ProviderScope(
      child: LogRoutineScreen(
        view: sampleLogRoutine,
        pick: state.state == 'legs-not-ready' ? 2 : 0,
        logged: state.state == 'logged',
      ),
    ),
  );

  testDesignCard(
    'tab-bar',
    (state) => _Backdrop(
      child: PulseTabBar(
        current: PulseTab.values.byName(state.state),
        onSelect: (_) {},
      ),
    ),
  );
}

/// The page the card renders the component on: white, or the browser's dark page in the dark theme.
class _Backdrop extends StatelessWidget {
  const _Backdrop({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => Material(
    color: Theme.of(context).brightness == Brightness.dark
        ? const Color(0xFF121212)
        : const Color(0xFFFFFFFF),
    child: Center(child: child),
  );
}
