// The MacroFactor import screen against its design card, with the card's invented data.
import 'package:pulse/api/api_client.dart';
import 'package:pulse/settings/import_screen.dart';

import '../design_cards/design_cards.dart';

final _imported = MacroFactorImport(
  source: 'macrofactor',
  importedAt: DateTime.utc(2026, 12, 18, 18),
  timeZone: 'Europe/Paris',
  first: '2026-03-02',
  last: '2026-12-18',
  workouts: 124,
  days: 292,
  skipped: 3,
  summary: 'Last import Dec 18: Mar 2 – Dec 18, 124 workouts',
);

final _last = MacroFactorImport(
  source: 'macrofactor',
  importedAt: DateTime.utc(2026, 11, 30, 18),
  timeZone: 'Europe/Paris',
  first: '2026-03-02',
  last: '2026-11-30',
  workouts: 108,
  days: 274,
  skipped: 0,
  summary: 'Last import Nov 30: Mar 2 – Nov 30, 108 workouts',
);

const _file = ImportFile(name: 'macrofactor-export.xlsx', bytes: 4200000);

void main() {
  testDesignCard(
    'settings-import',
    (state) => ImportScreen(
      state: switch (state.state) {
        'importing' => const ImportState(
          step: ImportStep.importing,
          file: _file,
          progress: 0.72,
        ),
        'imported' => ImportState(
          step: ImportStep.imported,
          file: _file,
          result: _imported,
          last: _imported,
        ),
        'rejected' => ImportState(
          step: ImportStep.rejected,
          file: const ImportFile(name: 'budget-2026.xlsx', bytes: 81000),
          last: _last,
          rejection: "budget-2026.xlsx isn't a MacroFactor export. Export your data from MacroFactor again and choose that file. Nothing changed.",
        ),
        _ => const ImportState(),
      },
      onChoose: () {},
      onWorkouts: () {},
    ),
  );
}
