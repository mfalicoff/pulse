import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'auth/auth.dart';
import 'health/health_sync.dart';
import 'notifications/routine_prompts.dart';
import 'notifications/server_notifications.dart';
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
  StreamSubscription<String>? _taps;

  @override
  void initState() {
    super.initState();
    // Writes made offline are retried, the phone's health data uploaded and the server's notifications shown, when
    // the app opens and whenever it comes back to the foreground.
    _lifecycle = AppLifecycleListener(onResume: _catchUp);
    _catchUp();
    // A tapped notification opens its screen, whether it launched the app or the app was running.
    final notifier = ref.read(localNotifierProvider);
    _taps = notifier.taps.listen(_opened);
    unawaited(
      notifier
          .launchPayload()
          .then((payload) {
            if (payload != null) _opened(payload);
          })
          .onError<Object>((_, _) {}),
    );
  }

  Future<void> _opened(String payload) async {
    final route = await ref.read(serverNotificationsProvider).open(payload);
    if (route != null && mounted) ref.read(routerProvider).go(route);
  }

  void _catchUp() {
    unawaited(
      ref
          .read(writeQueueProvider)
          .flush(ignoreBackoff: true)
          .onError<Object>((_, _) {}),
    );
    final notifications = ref.read(serverNotificationsProvider);
    final prompts = ref.read(routinePromptsProvider);
    unawaited(
      ref
          .read(healthSyncProvider)
          .run()
          .then<void>((_) => prompts.prompt())
          .then<void>((_) => notifications.deliver())
          .onError<Object>((_, _) {}),
    );
    unawaited(_askPermission(notifications));
  }

  /// Asks once for the phone's permission to show notifications, after the first sign-in.
  Future<void> _askPermission(ServerNotifications notifications) async {
    try {
      final auth = await ref.read(authProvider.notifier).current();
      if (auth.account != null) await notifications.askPermissionOnce();
    } on Object {
      // Asked again on the next open.
    }
  }

  @override
  void dispose() {
    unawaited(_taps?.cancel());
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
