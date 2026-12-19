import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/app.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/onboarding/welcome_screen.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';

void main() {
  Future<ProviderContainer> pumpApp(WidgetTester tester) async {
    final container = ProviderContainer(
      overrides: [
        sessionStoreProvider.overrideWithValue(MemorySessionStore()),
        jsonStoreProvider.overrideWithValue(MemoryJsonStore()),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const PulseApp()),
    );
    await tester.pumpAndSettle();
    return container;
  }

  Color background(WidgetTester tester) =>
      Theme.of(tester.element(find.byType(WelcomeScreen)))
          .scaffoldBackgroundColor;

  testWidgets('starts on Welcome in the dark theme when the system is dark', (
    tester,
  ) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await pumpApp(tester);

    expect(find.byType(WelcomeScreen), findsOneWidget);
    expect(background(tester), PulseColors.dark.bg);
  });

  testWidgets('follows a light system', (tester) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await pumpApp(tester);

    expect(background(tester), PulseColors.light.bg);
  });

  testWidgets('the theme mode setting overrides the system', (tester) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    final container = await pumpApp(tester);

    container.read(themeModeProvider.notifier).set(ThemeMode.dark);
    await tester.pumpAndSettle();

    expect(background(tester), PulseColors.dark.bg);
    expect(
      tester.element(find.byType(WelcomeScreen)).pulseColors,
      PulseColors.dark,
    );
  });

  testWidgets('theme changes are instant under reduced motion', (tester) async {
    tester.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
    await pumpApp(tester);

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.themeAnimationStyle!.duration, Duration.zero);
  });

  testWidgets('theme changes use the base duration with full motion', (
    tester,
  ) async {
    await pumpApp(tester);

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.themeAnimationStyle!.duration, PulseDurations.base);
    expect(app.themeAnimationStyle!.curve, PulseCurves.standard);
  });
}
