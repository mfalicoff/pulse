// The app on a device: run with `flutter test integration_test -d <device>`. CI runs it on an iOS simulator, where it
// proves the built app starts, loads its bundled assets and draws the first screen (Welcome, as nobody is signed in) in the generated theme.
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/main.dart' as app;
import 'package:pulse/onboarding/welcome_screen.dart';
import 'package:pulse/theme/pulse_theme.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('starts on Welcome in the theme of the system', (tester) async {
    app.main();
    // The app shows an empty start page until it has read the stored session from the Keychain or Keystore. That
    // read is a platform call that schedules no frame, so pumpAndSettle alone can return before it ends.
    final deadline = DateTime.now().add(const Duration(seconds: 20));
    while (find.byType(WelcomeScreen).evaluate().isEmpty &&
        DateTime.now().isBefore(deadline)) {
      await Future<void>.delayed(const Duration(milliseconds: 100));
      await tester.pump();
    }
    await tester.pumpAndSettle();

    expect(
      find.byType(WelcomeScreen),
      findsOneWidget,
      reason: 'on screen: ${_location(tester)}',
    );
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

/// The router's current location, to say where the app is when a test expected another screen.
String _location(WidgetTester tester) {
  final scaffolds = find.byType(Scaffold).evaluate();
  if (scaffolds.isEmpty) return 'no screen yet';
  return GoRouter.of(scaffolds.first).routerDelegate.currentConfiguration.uri
      .toString();
}
