import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'health/health_sync.dart';
import 'offline/write_queue.dart';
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

class PulseApp extends ConsumerStatefulWidget {
  const PulseApp({super.key});

  @override
  ConsumerState<PulseApp> createState() => _PulseAppState();
}

class _PulseAppState extends ConsumerState<PulseApp> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    // Writes made offline are retried, and the phone's health data uploaded, when the app opens and whenever it
    // comes back to the foreground.
    _lifecycle = AppLifecycleListener(onResume: _catchUp);
    _catchUp();
  }

  void _catchUp() {
    unawaited(
      ref
          .read(writeQueueProvider)
          .flush(ignoreBackoff: true)
          .onError<Object>((_, _) {}),
    );
    unawaited(
      ref
          .read(healthSyncProvider)
          .run()
          .then<void>((_) {})
          .onError<Object>((_, _) {}),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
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
