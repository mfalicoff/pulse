// The app on a device: run with `flutter test integration_test -d <device>`. CI runs it on an iOS simulator, where it
// proves the built app starts, loads its bundled assets and draws the first screen (Welcome, as nobody is signed in) in the generated theme.
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/main.dart' as app;
import 'package:pulse/onboarding/welcome_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('starts on Welcome in the theme of the system', (tester) async {
    app.main();
    await tester.pumpAndSettle();

    expect(find.byType(WelcomeScreen), findsOneWidget);
    final brightness = tester.platformDispatcher.platformBrightness;
    final context = tester.element(find.byType(WelcomeScreen));
    expect(
      Theme.of(context).scaffoldBackgroundColor,
      brightness == Brightness.dark
          ? PulseColors.dark.bg
          : PulseColors.light.bg,
    );
  });

  testWidgets('ships the bundled fonts with their licences', (tester) async {
    final packages = <String>{};
    await for (final entry in LicenseRegistry.licenses) {
      packages.addAll(entry.packages);
    }
    expect(packages, containsAll(['Inter', 'Space Grotesk']));
  });
}
