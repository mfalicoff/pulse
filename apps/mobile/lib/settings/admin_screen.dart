import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:share_plus/share_plus.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// One job's health across users, as a row of the admin's Jobs list.
@immutable
class AdminJobRow {
  const AdminJobRow({
    required this.title,
    this.subtitle,
    required this.value,
    required this.ok,
  });

  /// The row for [kind] from the job health `pulse-api` reports.
  factory AdminJobRow.fromHealth(JobHealth kind) {
    final (title, subtitle) = switch (kind.kind) {
      'garmin_sync' => ('Garmin sync', 'Hourly, per user'),
      'score_refresh' => ('Score refresh', 'After each sync'),
      'week_solve' => ('Week solve', 'Daily, per user'),
      final other => (_sentence(other), null),
    };
    final ok = kind.failing == 0;
    return AdminJobRow(
      title: title,
      subtitle: subtitle,
      value: ok ? 'All ok' : '${kind.users - kind.failing} of ${kind.users} ok',
      ok: ok,
    );
  }

  final String title;
  final String? subtitle;
  final String value;

  /// Green when it runs, red when it fails for someone.
  final bool ok;

  static String _sentence(String snake) {
    final words = snake.split('_').where((w) => w.isNotEmpty).join(' ');
    return words.isEmpty
        ? snake
        : '${words[0].toUpperCase()}${words.substring(1)}';
  }
}

/// A user on the server: who, and whether their syncs run. Never their health data.
@immutable
class AdminUserRow {
  const AdminUserRow({
    required this.name,
    required this.email,
    this.admin = false,
    required this.status,
    this.failing = false,
  });

  final String name;
  final String email;
  final bool admin;

  /// "Last sync 6 min ago", or why the sync fails.
  final String status;
  final bool failing;
}

/// An invite code the admin made.
@immutable
class AdminInviteRow {
  const AdminInviteRow({
    required this.code,
    required this.detail,
    this.open = false,
  });

  final String code;

  /// "Created 16 Dec · expires 23 Dec", or who used it.
  final String detail;

  /// Not used yet, so it can be revoked.
  final bool open;
}

/// What the admin's screen shows. Each list is left out when it is empty.
@immutable
class AdminOverview {
  const AdminOverview({
    this.jobs = const [],
    this.users = const [],
    this.invites = const [],
  });

  final List<AdminJobRow> jobs;
  final List<AdminUserRow> users;
  final List<AdminInviteRow> invites;
}

/// The job health across users, for the admin.
final adminOverviewProvider = FutureProvider.autoDispose<AdminOverview>((
  ref,
) async {
  final jobs = await ref.watch(apiProvider).getAdminJobs();
  // The users and invites lists, and the planner's reachability, have no endpoint yet: they are left out.
  return AdminOverview(
    jobs: [for (final k in jobs.kinds) AdminJobRow.fromHealth(k)],
  );
});

/// Users and invites (the `admin` card), the admin's only, opened from Settings.
class AdminRoute extends ConsumerStatefulWidget {
  const AdminRoute({super.key});

  @override
  ConsumerState<AdminRoute> createState() => _AdminRouteState();
}

class _AdminRouteState extends ConsumerState<AdminRoute> {
  String? _invite;
  bool _creating = false;
  bool _failed = false;

  Future<void> _create() async {
    if (_creating) return;
    setState(() {
      _creating = true;
      _failed = false;
    });
    try {
      final invite = await ref
          .read(apiProvider)
          .createInvite(body: const InviteRequest());
      if (mounted) setState(() => _invite = invite.code);
    } on Object {
      if (mounted) setState(() => _failed = true);
    } finally {
      if (mounted) setState(() => _creating = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final overview = ref.watch(adminOverviewProvider).value;
    if (overview == null) return const Scaffold();
    return AdminScreen(
      overview: overview,
      newInvite: _invite,
      creating: _creating,
      createFailed: _failed,
      onCreateInvite: _create,
      onCopy: (code) => Clipboard.setData(ClipboardData(text: code)),
      onShare: (code) =>
          SharePlus.instance.share(ShareParams(text: inviteMessage(code))),
    );
  }
}

/// What Share sends with a new invite code.
String inviteMessage(String code) =>
    'Your Pulse invite code: $code. It makes one account and works for 7 days.';

/// The admin's users and invites screen (the `admin` card).
class AdminScreen extends StatelessWidget {
  const AdminScreen({
    super.key,
    required this.overview,
    this.newInvite,
    this.creating = false,
    this.createFailed = false,
    this.onCreateInvite,
    this.onCopy,
    this.onShare,
    this.onRevoke,
  });

  final AdminOverview overview;

  /// The code just created, shown once.
  final String? newInvite;
  final bool creating;
  final bool createFailed;
  final VoidCallback? onCreateInvite;
  final ValueChanged<String>? onCopy;
  final ValueChanged<String>? onShare;

  /// Revokes an open invite; null leaves Revoke out.
  final ValueChanged<String>? onRevoke;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final o = overview;
    final created = newInvite;
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Users and invites',
      lede:
          "Who has an account on this server and whether their syncs run. Nobody's health data shows here, "
          'yours included.',
      children: [
        if (o.jobs.isNotEmpty)
          SettingsSection(
            title: 'Jobs · last 24 hours',
            child: SettingsList(
              children: [
                for (final j in o.jobs)
                  SettingsRow(
                    leading: Container(
                      width: 10,
                      height: 10,
                      decoration: BoxDecoration(
                        color: j.ok ? c.stateHigh : c.stateLow,
                        shape: BoxShape.circle,
                      ),
                    ),
                    title: j.title,
                    subtitle: j.subtitle,
                    value: j.value,
                    valueColor: (c) => j.ok ? c.stateHigh : c.stateLow,
                  ),
              ],
            ),
          ),
        if (o.users.isNotEmpty)
          SettingsSection(
            title: 'Users · ${o.users.length}',
            child: SettingsList(
              children: [
                for (final u in o.users)
                  SettingsRow(
                    leading: SettingsAvatar(u.name),
                    title: u.name,
                    badge: u.admin ? 'Admin' : null,
                    subtitle: u.email,
                    extra: Text(
                      u.status,
                      style: SettingsText.sub(
                        c,
                        color: u.failing ? c.stateLow : null,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        if (created != null || o.invites.isNotEmpty)
          SettingsSection(
            title: 'Invites',
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (created != null)
                  _NewInvite(code: created, onCopy: onCopy, onShare: onShare),
                if (created != null && o.invites.isNotEmpty)
                  const SizedBox(height: PulseSpacing.space2),
                if (o.invites.isNotEmpty)
                  SettingsList(
                    children: [
                      for (final v in o.invites)
                        _InviteRow(
                          invite: v,
                          onRevoke: v.open && onRevoke != null
                              ? () => onRevoke!(v.code)
                              : null,
                        ),
                    ],
                  ),
              ],
            ),
          ),
        if (created == null)
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              PulseButton(
                label: 'Create invite',
                icon: PulseIcon.plus,
                busy: creating,
                onPressed: onCreateInvite,
              ),
              if (createFailed) ...[
                const SizedBox(height: PulseSpacing.space2),
                Semantics(
                  liveRegion: true,
                  child: Text(
                    "Couldn't create an invite. Try again.",
                    textAlign: TextAlign.center,
                    style: SettingsText.sub(c, color: c.stateLow),
                  ),
                ),
              ],
            ],
          ),
      ],
    );
  }
}

/// The invite just created: its code once, to copy or share.
class _NewInvite extends StatelessWidget {
  const _NewInvite({required this.code, this.onCopy, this.onShare});

  final String code;
  final ValueChanged<String>? onCopy;
  final ValueChanged<String>? onShare;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return SettingsCard(
      gap: 14,
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('New invite', style: SettingsText.title(c, size: 17)),
            const SizedBox(height: 2),
            Text(
              'Send this code to one person. It makes one account and works for 7 days.',
              style: SettingsText.sub(c),
            ),
          ],
        ),
        Container(
          padding: const EdgeInsets.all(18),
          decoration: BoxDecoration(
            color: c.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
          ),
          child: SelectableText(
            code,
            textAlign: TextAlign.center,
            style: SettingsText.numerals(
              c,
              size: 32,
              height: 38,
              weight: FontWeight.w600,
              tracking: 0.1,
            ),
          ),
        ),
        Row(
          children: [
            Expanded(
              child: PulseButton(
                label: 'Copy',
                kind: PulseButtonKind.secondary,
                onPressed: onCopy == null ? null : () => onCopy!(code),
              ),
            ),
            const SizedBox(width: PulseSpacing.space2),
            Expanded(
              child: PulseButton(
                label: 'Share',
                onPressed: onShare == null ? null : () => onShare!(code),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

/// An invite in the list: its code in Space Grotesk, what became of it, and Revoke while it is open.
class _InviteRow extends StatelessWidget {
  const _InviteRow({required this.invite, this.onRevoke});

  final AdminInviteRow invite;
  final VoidCallback? onRevoke;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: PulseSpacing.space4,
        vertical: 14,
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  invite.code,
                  style: SettingsText.numerals(
                    c,
                    weight: FontWeight.w600,
                    tracking: 0.08,
                    color: invite.open ? c.ink : c.inkMuted,
                  ),
                ),
                Text(invite.detail, style: SettingsText.sub(c)),
              ],
            ),
          ),
          if (onRevoke != null) ...[
            const SizedBox(width: PulseSpacing.space3),
            SettingsRowAction(
              label: 'Revoke',
              semanticLabel: 'Revoke invite ${invite.code}',
              padding: EdgeInsets.zero,
              onTap: onRevoke,
            ),
          ],
        ],
      ),
    );
  }
}
