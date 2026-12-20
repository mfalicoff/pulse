// The settings index opens the screens it lists, with invented account data.
import 'package:flutter_test/flutter_test.dart';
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
}
