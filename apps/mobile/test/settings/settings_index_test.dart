// The settings index opens the screens it lists, with invented account data.
import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/api/api.g.dart' show SexForCalculations;
import 'package:material_ui/material_ui.dart';
import 'package:pulse/routines/routes.dart';
import 'package:pulse/settings/routes.dart';
import 'package:pulse/settings/settings_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';

void main() {
  testWidgets('Routines opens the routines list with the Settings back link', (
    tester,
  ) async {
    final opened = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: pulseTheme(Brightness.dark),
        home: SettingsScreen(
          summary: const SettingsSummary(
            email: 'invented@example.com',
            admin: false,
            server: 'pulse.example.net',
            routines: 2,
          ),
          onOpen: opened.add,
        ),
      ),
    );

    await tester.tap(find.text('Routines'));
    await tester.ensureVisible(find.text('Import from MacroFactor'));
    await tester.tap(find.text('Import from MacroFactor'));
    await tester.ensureVisible(find.text('Units'));
    await tester.tap(find.text('Units'));
    expect(opened, [
      RoutineRoutes.fromSettings,
      SettingsRoutes.import,
      SettingsRoutes.units,
    ]);
  });

  testWidgets('Sex for calculations is picked in place', (tester) async {
    final picked = <SexForCalculations>[];
    // Tall enough to show the row without scrolling.
    tester.view.physicalSize = const Size(390, 1420);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: pulseTheme(Brightness.dark),
        home: SettingsScreen(
          summary: const SettingsSummary(
            email: 'invented@example.com',
            admin: false,
            server: 'pulse.example.net',
            sex: SexForCalculations.female,
          ),
          onSex: picked.add,
        ),
      ),
    );

    expect(
      tester.getSemantics(find.bySemanticsLabel('Female')),
      isSemantics(isSelected: true),
    );
    await tester.tap(find.text('Male'));
    await tester.tap(find.text('Not set'));
    expect(picked, [SexForCalculations.male, SexForCalculations.notSet]);
  });
}
