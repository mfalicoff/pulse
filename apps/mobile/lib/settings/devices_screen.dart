import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/pulse_theme.dart';
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// A device signed in to the account, as the devices card lists it.
@immutable
class DeviceItem {
  const DeviceItem({
    required this.id,
    required this.name,
    this.platform,
    required this.active,
    required this.current,
  });

  /// From the API's [Device], with its last use told relative to [now].
  factory DeviceItem.fromDevice(Device device, DateTime now) => DeviceItem(
    id: device.id,
    name: device.name,
    active: activeLabel(device.lastUsedAt, now),
    current: device.current,
  );

  final String id;
  final String name;

  /// Such as `Android` or `iPadOS`; the server doesn't say yet, so it is left out until it does.
  final String? platform;

  /// Such as `active now` or `active 3 days ago`.
  final String active;

  /// This phone.
  final bool current;

  bool get tablet => name.contains('iPad');
}

/// When a device was last used, relative to [now]: `active now`, `active 5 min ago`, `active 3 hours ago`,
/// `active 3 days ago`, `active 6 weeks ago` or `active 4 months ago`.
String activeLabel(DateTime lastUsed, DateTime now) {
  final ago = now.difference(lastUsed);
  String n(int count, String unit) =>
      'active $count $unit${count == 1 ? '' : 's'} ago';
  if (ago.inMinutes < 5) return 'active now';
  if (ago.inMinutes < 60) return 'active ${ago.inMinutes} min ago';
  if (ago.inHours < 24) return n(ago.inHours, 'hour');
  if (ago.inDays < 14) return n(ago.inDays, 'day');
  if (ago.inDays < 60) return n(ago.inDays ~/ 7, 'week');
  return n(ago.inDays ~/ 30, 'month');
}

/// The account's devices, with the one signed out last (for its banner).
@immutable
class DevicesState {
  const DevicesState(this.devices, {this.signedOut});

  final List<DeviceItem> devices;

  /// The name of the device signed out last.
  final String? signedOut;
}

/// The account's devices: listed from the server, with the device signed out last.
final devicesProvider =
    AsyncNotifierProvider.autoDispose<DevicesController, DevicesState>(
      DevicesController.new,
    );

class DevicesController extends AsyncNotifier<DevicesState> {
  @override
  Future<DevicesState> build() async => DevicesState(await _list());

  Future<List<DeviceItem>> _list() async {
    final list = await ref.read(apiProvider).listDevices();
    final now = ref.read(clockProvider)();
    return [for (final d in list.devices) DeviceItem.fromDevice(d, now)];
  }

  /// Signs [device] out. Signing this phone out signs the app out.
  Future<void> signOut(DeviceItem device) async {
    if (device.current) {
      await ref.read(authProvider.notifier).signOut();
      return;
    }
    await ref.read(apiProvider).revokeDevice(device.id);
    state = AsyncData(DevicesState(await _list(), signedOut: device.name));
  }

  /// Signs every device but this phone out.
  Future<void> signOutOthers() async {
    final others = [
      for (final d in state.value?.devices ?? const <DeviceItem>[])
        if (!d.current) d,
    ];
    if (others.isEmpty) return;
    final api = ref.read(apiProvider);
    for (final d in others) {
      await api.revokeDevice(d.id);
    }
    state = AsyncData(
      DevicesState(
        await _list(),
        signedOut: others.length == 1
            ? others.single.name
            : '${others.length} devices',
      ),
    );
  }
}

/// Settings: devices, loaded from the server.
class DevicesRoute extends ConsumerWidget {
  const DevicesRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final state = ref.watch(devicesProvider).value;
    if (state == null) return const Scaffold();
    final controller = ref.read(devicesProvider.notifier);
    return DevicesScreen(
      devices: state.devices,
      signedOut: state.signedOut,
      onSignOut: controller.signOut,
      onSignOutOthers: controller.signOutOthers,
    );
  }
}

/// The devices signed in to the account (the `settings-devices` card).
class DevicesScreen extends StatelessWidget {
  const DevicesScreen({
    super.key,
    required this.devices,
    this.signedOut,
    this.onSignOut,
    this.onSignOutOthers,
  });

  final List<DeviceItem> devices;

  /// The device signed out last, shown in a banner.
  final String? signedOut;
  final ValueChanged<DeviceItem>? onSignOut;
  final VoidCallback? onSignOutOthers;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Devices',
      footer: PulseButton(
        label: 'Sign out all other devices',
        kind: PulseButtonKind.secondary,
        color: (c) => c.stateLow,
        onPressed: devices.any((d) => !d.current) ? onSignOutOthers : null,
      ),
      children: [
        SettingsSection(
          title: 'Signed in',
          child: SettingsList(
            children: [
              for (final d in devices)
                SettingsRow(
                  leading: SettingsIconTile(
                    icon: DraftIconView(
                      d.tablet ? DraftIcon.tablet : DraftIcon.phone,
                    ),
                  ),
                  title: d.name,
                  badge: d.current ? 'This phone' : null,
                  subtitle: [?d.platform, d.active].join(' · '),
                  trailing: d.current
                      ? null
                      : SettingsRowAction(
                          label: 'Sign out',
                          semanticLabel: 'Sign out ${d.name}',
                          onTap: onSignOut == null ? null : () => onSignOut!(d),
                        ),
                ),
            ],
          ),
        ),
        const SettingsNote(
          "Signing a device out ends its session at once; it needs your password to come back. If a device's "
          'sign-in is ever used twice, Pulse signs that device out by itself.',
        ),
        if (signedOut case final name?)
          SettingsBanner(
            center: true,
            icon: PulseIconView(PulseIcon.check, size: 20, color: c.ink),
            child: Text('$name signed out', style: SettingsText.title(c)),
          ),
      ],
    );
  }
}
