// The cycle tracking and export screens against their design cards, with the cards' invented data.
import 'package:pulse/settings/cycle_screen.dart';
import 'package:pulse/settings/export_screen.dart';

import '../design_cards/design_cards.dart';

const _on = CycleSettings(
  on: true,
  estimate: CycleEstimate(
    day: 22,
    phase: CyclePhase.luteal,
    estimated: true,
    summary: 'Next period expected around 25 Dec. Cycle length learned from your last 4 cycles: 29 days.',
    phaseDays: [5, 8, 3, 13],
  ),
  baselineCycles: 4,
);

void main() {
  testDesignCard(
    'settings-cycle',
    (state) => CycleScreen(
      settings: state.state == 'on' ? _on : const CycleSettings(),
      onToggle: (_) {},
      onSource: (_) {},
      onSymptoms: (_) {},
      onDelete: () {},
    ),
  );

  testDesignCard(
    'settings-export',
    (state) => ExportScreen(
      state: switch (state.state) {
        'preparing' => const ExportState(
          step: ExportStep.preparing,
          progress: 0.64,
        ),
        'ready' => ExportState(
          step: ExportStep.ready,
          file: ExportFile(
            path: '/tmp/pulse-export-2026-12-18.zip',
            name: 'pulse-export-2026-12-18.zip',
            bytes: 412 * 1000 * 1000,
            readyUntil: DateTime(2026, 12, 25, 12),
          ),
        ),
        _ => const ExportState(),
      },
      onPrepare: () {},
      onDownload: (_) {},
    ),
  );
}
