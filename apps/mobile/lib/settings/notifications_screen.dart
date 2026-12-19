import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../onboarding/onboarding_layout.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'preferences.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// Whether the phone lets Pulse raise notifications, and its settings page for them.
abstract interface class NotificationPermission {
  /// False when the phone blocks Pulse's notifications.
  Future<bool> areEnabled();

  /// Opens the phone's notification settings for Pulse.
  Future<void> openSettings();
}

/// [NotificationPermission] over the `pulse/notifications` channel, which the Android app answers. Where nothing
/// answers (iOS for now, and tests), notifications count as allowed.
class ChannelNotificationPermission implements NotificationPermission {
  const ChannelNotificationPermission();

  static const channel = MethodChannel('pulse/notifications');

  @override
  Future<bool> areEnabled() async {
    try {
      return await channel.invokeMethod<bool>('areEnabled') ?? true;
    } on MissingPluginException {
      return true;
    } on PlatformException {
      return true;
    }
  }

  @override
  Future<void> openSettings() async {
    try {
      await channel.invokeMethod<void>('openSettings');
    } on MissingPluginException {
      // Nothing to open on this platform yet.
    } on PlatformException {
      // The phone has no such page.
    }
  }
}

final notificationPermissionProvider = Provider<NotificationPermission>(
  (ref) => const ChannelNotificationPermission(),
);

/// Whether the phone lets Pulse raise notifications, read again each time the screen opens or the app comes back.
final notificationsAllowedProvider = FutureProvider.autoDispose<bool>(
  (ref) => ref.watch(notificationPermissionProvider).areEnabled(),
);

/// A time as the card writes it: `7:30 am`, `10:00 pm`.
String formatNotificationTime(TimeOfDay t) {
  final hour = t.hourOfPeriod == 0 ? 12 : t.hourOfPeriod;
  final minute = t.minute.toString().padLeft(2, '0');
  return '$hour:$minute ${t.period == DayPeriod.am ? 'am' : 'pm'}';
}

/// The times a notification setting has.
enum NotificationTime { checkIn, quietFrom, quietTo }

/// Settings: notifications, on the phone's notification settings.
class NotificationsRoute extends ConsumerStatefulWidget {
  const NotificationsRoute({super.key});

  @override
  ConsumerState<NotificationsRoute> createState() => _NotificationsRouteState();
}

class _NotificationsRouteState extends ConsumerState<NotificationsRoute> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    // Back from the phone's settings: read the permission again.
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.invalidate(notificationsAllowedProvider),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _pick(NotificationSettings s, NotificationTime which) async {
    final initial = switch (which) {
      NotificationTime.checkIn => s.checkInAt,
      NotificationTime.quietFrom => s.quietFrom,
      NotificationTime.quietTo => s.quietTo,
    };
    final picked = await showTimePicker(context: context, initialTime: initial);
    if (picked == null || !mounted) return;
    final current = ref.read(notificationSettingsProvider).value ?? s;
    await ref.read(notificationSettingsProvider.notifier).set(switch (which) {
      NotificationTime.checkIn => current.copyWith(checkInAt: picked),
      NotificationTime.quietFrom => current.copyWith(quietFrom: picked),
      NotificationTime.quietTo => current.copyWith(quietTo: picked),
    });
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(notificationSettingsProvider).value;
    if (settings == null) return const Scaffold();
    final allowed = ref.watch(notificationsAllowedProvider).value ?? true;
    return NotificationsScreen(
      settings: settings,
      blocked: !allowed,
      onChanged: (s) => ref.read(notificationSettingsProvider.notifier).set(s),
      onPickTime: (which) => _pick(settings, which),
      onOpenPhoneSettings: () =>
          ref.read(notificationPermissionProvider).openSettings(),
    );
  }
}

/// Settings: notifications (the `settings-notifications` card).
class NotificationsScreen extends StatelessWidget {
  const NotificationsScreen({
    super.key,
    required this.settings,
    this.blocked = false,
    this.onChanged,
    this.onPickTime,
    this.onOpenPhoneSettings,
  });

  final NotificationSettings settings;

  /// The phone blocks Pulse's notifications.
  final bool blocked;
  final ValueChanged<NotificationSettings>? onChanged;
  final ValueChanged<NotificationTime>? onPickTime;
  final VoidCallback? onOpenPhoneSettings;

  @override
  Widget build(BuildContext context) {
    final s = settings;
    final c = context.pulseColors;
    void change(NotificationSettings next) => onChanged?.call(next);
    Widget toggle(
      bool value,
      String label,
      NotificationSettings Function(bool) next,
    ) => PulseSwitch(
      value: value,
      label: label,
      onChanged: onChanged == null ? null : (v) => change(next(v)),
    );
    Widget time(TimeOfDay t, NotificationTime which, String label) => _TimeChip(
      text: formatNotificationTime(t),
      label: label,
      onTap: onPickTime == null ? null : () => onPickTime!(which),
    );

    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Notifications',
      children: [
        if (blocked)
          SettingsBanner(
            color: (c) => c.fuelSoft,
            icon: PulseIconView(PulseIcon.alert, size: 20, color: c.stateMid),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Notifications are off for Pulse',
                  style: SettingsText.title(c),
                ),
                const SizedBox(height: 2),
                Text(
                  'Your phone blocks them, so none of these can reach you. Turn them on in the phone\'s settings.',
                  style: SettingsText.sub(c),
                ),
                const SizedBox(height: 10),
                PulseButton(
                  label: 'Open phone settings',
                  kind: PulseButtonKind.secondary,
                  height: 40,
                  expand: false,
                  onPressed: onOpenPhoneSettings,
                ),
              ],
            ),
          ),
        SettingsSection(
          title: 'Training',
          child: SettingsList(
            children: [
              SettingsRow(
                title: 'Which routine?',
                subtitle:
                    "After a strength session that doesn't name its routine",
                trailing: toggle(
                  s.whichRoutine,
                  'Which routine?',
                  (v) => s.copyWith(whichRoutine: v),
                ),
              ),
              SettingsRow(
                title: 'Morning recovery',
                subtitle: 'When your score and strain target are ready',
                trailing: toggle(
                  s.morningRecovery,
                  'Morning recovery',
                  (v) => s.copyWith(morningRecovery: v),
                ),
              ),
              SettingsRow(
                title: 'Check-in reminder',
                subtitle: 'Every day',
                trailing: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Semantics(
                      button: onPickTime != null,
                      label: 'Reminder time',
                      child: GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: onPickTime == null
                            ? null
                            : () => onPickTime!(NotificationTime.checkIn),
                        child: Text(
                          formatNotificationTime(s.checkInAt),
                          style: SettingsText.value(c),
                        ),
                      ),
                    ),
                    const SizedBox(width: PulseSpacing.space3),
                    toggle(
                      s.checkInReminder,
                      'Check-in reminder',
                      (v) => s.copyWith(checkInReminder: v),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
        SettingsSection(
          title: 'Problems',
          child: SettingsList(
            children: [
              SettingsRow(
                title: 'Garmin key and sync',
                subtitle: 'A key about to expire, or a sync that keeps failing',
                trailing: toggle(
                  s.garmin,
                  'Garmin key and sync',
                  (v) => s.copyWith(garmin: v),
                ),
              ),
            ],
          ),
        ),
        SettingsSection(
          title: 'Quiet hours',
          child: SettingsList(
            children: [
              SettingsRow(
                title: 'Quiet hours',
                subtitle: 'Held until they end, then shown together',
                trailing: toggle(
                  s.quietHours,
                  'Quiet hours',
                  (v) => s.copyWith(quietHours: v),
                ),
              ),
              SettingsRow(
                title: 'From',
                titleWeight: FontWeight.w500,
                trailing: time(
                  s.quietFrom,
                  NotificationTime.quietFrom,
                  'Quiet from',
                ),
              ),
              SettingsRow(
                title: 'To',
                titleWeight: FontWeight.w500,
                trailing: time(
                  s.quietTo,
                  NotificationTime.quietTo,
                  'Quiet until',
                ),
              ),
            ],
          ),
        ),
        const SettingsNote(
          'Pulse raises notifications on this phone; nothing passes through a push service. Cycle data never appears in one.',
        ),
      ],
    );
  }
}

/// A time on a `surface-2` chip, in Space Grotesk.
class _TimeChip extends StatelessWidget {
  const _TimeChip({required this.text, required this.label, this.onTap});

  final String text;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Semantics(
      button: true,
      label: '$label, $text',
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          decoration: BoxDecoration(
            color: c.surface2,
            borderRadius: BorderRadius.circular(10),
          ),
          child: Text(
            text,
            style: SettingsText.numerals(c, weight: FontWeight.w600),
          ),
        ),
      ),
    );
  }
}
