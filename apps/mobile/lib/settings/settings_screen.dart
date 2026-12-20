import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart' show SexForCalculations;
import '../auth/auth.dart';
import '../connect/connect_data.dart';
import '../connect/routes.dart';
import '../onboarding/onboarding_layout.dart';
import '../routines/routes.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'preferences.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// The app's version, as the build names it (`flutter build --build-name`), or empty.
final appVersionProvider = Provider<String>(
  (ref) => const String.fromEnvironment('FLUTTER_BUILD_NAME'),
);

/// What the settings index shows about the account. A value that isn't known (yet) is null and left out.
@immutable
class SettingsSummary {
  const SettingsSummary({
    this.name,
    required this.email,
    required this.admin,
    required this.server,
    this.version = '',
    this.connected,
    this.routines,
    this.units = UnitSystem.metric,
    this.cycleTracking = false,
    this.sex = SexForCalculations.notSet,
    this.notificationsOn,
    this.devices,
    this.users,
  });

  /// The account's name, when it has one; the email stands in for it otherwise.
  final String? name;
  final String email;
  final bool admin;

  /// The server, as `pulse.example.net`.
  final String server;
  final String version;

  /// How many data sources are connected.
  final int? connected;
  final int? routines;
  final UnitSystem units;
  final bool cycleTracking;

  /// The sex the calculations use (the workout detail's TRIMP).
  final SexForCalculations sex;
  final int? notificationsOn;
  final int? devices;
  final int? users;
}

/// The signed-in account's settings summary: the account, and the counts each row shows, each left out when it
/// can't be read.
final settingsSummaryProvider = FutureProvider.autoDispose<SettingsSummary?>((
  ref,
) async {
  final auth = await ref.watch(authProvider.future);
  final account = auth.account;
  final server = auth.server;
  if (account == null || server == null) return null;
  final api = ref.watch(apiProvider);
  Future<T?> maybe<T>(Future<T> Function() read) async {
    try {
      return await read();
    } on Exception {
      return null;
    }
  }

  final devices = maybe(() => api.listDevices());
  final routines = maybe(() => api.listRoutines());
  final jobs = account.isAdmin ? maybe(() => api.getAdminJobs()) : null;
  final connect = maybe(() => ref.watch(connectProvider.future));
  final units = await ref.watch(unitSettingsProvider.future);
  final notifications = await ref.watch(notificationSettingsProvider.future);
  final sex = await ref.watch(sexForCalculationsProvider.future);
  return SettingsSummary(
    name: account.name,
    email: account.email,
    admin: account.isAdmin,
    server: serverLabel(server),
    version: ref.watch(appVersionProvider),
    connected: (await connect)?.connectedCount,
    routines: (await routines)?.routines.length,
    units: units.system,
    sex: sex,
    notificationsOn: notifications.enabledCount,
    devices: (await devices)?.devices.length,
    users: (await jobs)?.users.length,
  );
});

/// Settings, opened from Today: the signed-in account's settings as the `settings` card draws them.
class SettingsRoute extends ConsumerWidget {
  const SettingsRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final summary = ref.watch(settingsSummaryProvider).value;
    if (summary == null) return const Scaffold();
    return SettingsScreen(
      summary: summary,
      onOpen: (route) => context.push(route),
      onSex: (sex) => ref.read(sexForCalculationsProvider.notifier).set(sex),
      onSignOut: () => ref.read(authProvider.notifier).signOut(),
    );
  }
}

/// The settings index (the `settings` card).
class SettingsScreen extends StatelessWidget {
  const SettingsScreen({
    super.key,
    required this.summary,
    this.onOpen,
    this.onSex,
    this.onSignOut,
  });

  final SettingsSummary summary;

  /// Opens one of [SettingsRoutes].
  final ValueChanged<String>? onOpen;

  /// Picks the sex for calculations, in place.
  final ValueChanged<SexForCalculations>? onSex;
  final VoidCallback? onSignOut;

  @override
  Widget build(BuildContext context) {
    final s = summary;
    VoidCallback? open(String route) =>
        onOpen == null ? null : () => onOpen!(route);
    Widget tile(Widget icon) => SettingsIconTile(icon: icon);

    return SettingsPage(
      back: 'Today',
      onBack: () => goBack(context, '/'),
      title: 'Settings',
      children: [
        SettingsList(
          children: [
            SettingsRow(
              leading: SettingsAvatar(
                s.name ?? s.email,
                size: 48,
                fontSize: 20,
              ),
              title: s.name ?? s.email,
              titleSize: 17,
              subtitle: s.name == null ? null : s.email,
              verticalPadding: 16,
              onTap: open(SettingsRoutes.account),
              chevron: true,
            ),
          ],
        ),
        SettingsSection(
          title: 'Your data',
          child: SettingsList(
            children: [
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.sync)),
                title: 'Connect data',
                subtitle: 'Garmin, Health Connect, MacroFactor',
                value: s.connected == null ? null : '${s.connected} on',
                onTap: open(ConnectRoutes.connect),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.zones)),
                title: 'Training zones',
                subtitle: 'Heart rate, pace, power, swim',
                onTap: open(SettingsRoutes.zones),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.train)),
                title: 'Routines',
                subtitle: 'Your MacroFactor program',
                value: s.routines?.toString(),
                onTap: open(RoutineRoutes.fromSettings),
                chevron: true,
              ),
              SettingsRow(
                // The design system has no upload icon yet: download, turned upside down.
                leading: tile(
                  Transform.flip(
                    flipY: true,
                    child: const PulseIconView(PulseIcon.download),
                  ),
                ),
                title: 'Import from MacroFactor',
                subtitle: 'Food history and real sets',
                onTap: open(SettingsRoutes.import),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.units)),
                title: 'Units',
                value: s.units.label,
                onTap: open(SettingsRoutes.units),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.today)),
                title: 'Cycle tracking',
                value: s.cycleTracking ? 'On' : 'Off',
                onTap: open(SettingsRoutes.cycle),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.heart)),
                title: 'Sex for calculations',
                subtitle: 'Weights heart rate load (TRIMP). Not set uses the average.',
                extra: Padding(
                  padding: const EdgeInsets.only(top: 10),
                  child: PulseSegmented<SexForCalculations>(
                    options: [
                      for (final sex in const [
                        SexForCalculations.male,
                        SexForCalculations.female,
                        SexForCalculations.notSet,
                      ])
                        (sex, sex.label),
                    ],
                    selected: s.sex,
                    onSelected: onSex,
                  ),
                ),
              ),
            ],
          ),
        ),
        SettingsSection(
          title: 'App',
          child: SettingsList(
            children: [
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.bell)),
                title: 'Notifications',
                value: s.notificationsOn == null
                    ? null
                    : '${s.notificationsOn} on',
                onTap: open(SettingsRoutes.notifications),
                chevron: true,
              ),
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.phone)),
                title: 'Devices',
                subtitle: "Where you're signed in",
                value: s.devices?.toString(),
                onTap: open(SettingsRoutes.devices),
                chevron: true,
              ),
            ],
          ),
        ),
        SettingsSection(
          title: "Your account's data",
          child: SettingsList(
            children: [
              SettingsRow(
                leading: tile(const PulseIconView(PulseIcon.download)),
                title: 'Export your data',
                subtitle: 'Everything, as JSON and FIT files',
                onTap: open(SettingsRoutes.export),
                chevron: true,
              ),
              SettingsRow(
                leading: SettingsIconTile(
                  icon: const PulseIconView(PulseIcon.trash),
                  background: (c) => c.muscleSoft,
                  color: (c) => c.stateLow,
                ),
                title: 'Delete account',
                titleColor: (c) => c.stateLow,
                onTap: open(SettingsRoutes.delete),
                chevron: true,
              ),
            ],
          ),
        ),
        if (s.admin)
          SettingsSection(
            title: 'This server',
            child: SettingsList(
              children: [
                SettingsRow(
                  leading: tile(const PulseIconView(PulseIcon.users)),
                  title: 'Users and invites',
                  subtitle: 'Accounts and sync health',
                  value: s.users == null
                      ? null
                      : '${s.users} ${s.users == 1 ? 'user' : 'users'}',
                  onTap: open(SettingsRoutes.admin),
                  chevron: true,
                ),
              ],
            ),
          ),
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            PulseButton(
              label: 'Sign out',
              kind: PulseButtonKind.secondary,
              onPressed: onSignOut,
            ),
            // The card pulls the note 8 points closer than the 24 between sections.
            const SizedBox(height: PulseSpacing.space4),
            SettingsNote(
              [
                s.server,
                if (s.version.isNotEmpty) 'Pulse ${s.version}',
              ].join(' · '),
              textAlign: TextAlign.center,
            ),
          ],
        ),
      ],
    );
  }
}
