import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'router.dart';
import 'theme/motion.dart';
import 'theme/pulse_theme.dart';

/// Which theme the app shows. It follows the system until a setting changes it.
final themeModeProvider = NotifierProvider<ThemeModeController, ThemeMode>(
  ThemeModeController.new,
);

class ThemeModeController extends Notifier<ThemeMode> {
  @override
  ThemeMode build() => ThemeMode.system;

  void set(ThemeMode mode) => state = mode;
}

final _dark = pulseTheme(Brightness.dark);
final _light = pulseTheme(Brightness.light);

class PulseApp extends ConsumerWidget {
  const PulseApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final motion = context.pulseMotion;
    return MaterialApp.router(
      title: 'Pulse',
      debugShowCheckedModeBanner: false,
      theme: _light,
      darkTheme: _dark,
      themeMode: ref.watch(themeModeProvider),
      themeAnimationStyle: AnimationStyle(
        duration: motion.duration(PulseDurations.base),
        curve: PulseCurves.standard,
      ),
      routerConfig: ref.watch(routerProvider),
    );
  }
}
