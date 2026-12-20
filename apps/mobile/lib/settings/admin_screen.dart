import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:share_plus/share_plus.dart';

import '../api/api_client.dart';
import '../connect/connect_screen.dart' show agoLabel;
import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'account_screen.dart' show dayMonth;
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

  /// Whether `pulse-planner` answers.
  factory AdminJobRow.planner(PlannerStatus status) => AdminJobRow(
    title: 'Planner',
    subtitle: 'The planning service',
    value: status.reachable ? 'Reachable' : 'Unreachable',
    ok: status.reachable,
  );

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
    this.name,
    required this.email,
    this.admin = false,
    required this.status,
    this.failing = false,
  });

  /// The row for [user] at [now]: titled by the email, since accounts have no name yet.
  factory AdminUserRow.fromUser(AdminUser user, DateTime now) {
    final sync = user.jobs.where((j) => j.kind == 'garmin_sync').firstOrNull;
    final (status, failing) = syncStatus(sync, now);
    return AdminUserRow(
      email: user.email,
      admin: user.isAdmin,
      status: status,
      failing: failing,
    );
  }

  /// Shown as the title above the email; without one the email is the title.
  final String? name;
  final String email;
  final bool admin;

  /// "Last sync 6 min ago", or why the sync fails.
  final String status;
  final bool failing;

  /// A user's Garmin sync in words at [now], and whether it fails.
  static (String, bool) syncStatus(JobStatus? sync, DateTime now) {
    if (sync == null) return ('No Garmin sync yet', false);
    final since = sync.failingSince;
    if (sync.lastStatus == JobRunStatus.failed && since != null) {
      final why = sync.lastError == null ? '' : ' · ${_words(sync.lastError!)}';
      final ago = now.difference(since);
      final lasting = ago.inMinutes < 1 ? '' : ' for ${_duration(ago)}';
      return ('Garmin sync failing$lasting$why', true);
    }
    final ok = sync.lastSuccessAt;
    if (ok == null) return ('No Garmin sync yet', false);
    return ('Last sync ${agoLabel(ok, now)}', false);
  }

  static String _duration(Duration d) {
    String n(int count, String unit) => '$count $unit${count == 1 ? '' : 's'}';
    if (d.inHours < 1) return '${d.inMinutes} min';
    if (d.inDays < 1) return n(d.inHours, 'hour');
    return n(d.inDays, 'day');
  }

  static String _words(String code) =>
      code.split('_').where((w) => w.isNotEmpty).join(' ');
}

/// An invite the admin made.
@immutable
class AdminInviteRow {
  const AdminInviteRow({
    this.id,
    required this.title,
    this.isCode = false,
    required this.detail,
    this.open = false,
  });

  /// The row for [invite] at [now]. The server keeps only a code's hash, so a listed invite is titled by what
  /// became of it.
  factory AdminInviteRow.fromInvite(AdminInvite invite, DateTime now) {
    final usedAt = invite.usedAt;
    if (usedAt != null) {
      final by = invite.usedBy?.email;
      return AdminInviteRow(
        id: invite.id,
        title: 'Used invite',
        detail: by == null
            ? 'Used on ${dayMonth(usedAt)}'
            : 'Used by $by on ${dayMonth(usedAt)}',
      );
    }
    final created = dayMonth(invite.createdAt);
    final expires = dayMonth(invite.expiresAt);
    if (!invite.expiresAt.isAfter(now)) {
      return AdminInviteRow(
        id: invite.id,
        title: 'Expired invite',
        detail: 'Created $created · expired $expires',
      );
    }
    return AdminInviteRow(
      id: invite.id,
      title: 'Open invite',
      detail: 'Created $created · expires $expires',
      open: true,
    );
  }

  /// The server's id, which Revoke sends; null leaves Revoke out.
  final String? id;

  /// The code (in Space Grotesk, when [isCode]) or what became of the invite.
  final String title;
  final bool isCode;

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

/// The job health, the users, the invites and the planner, for the admin. A list a server doesn't serve yet is
/// left out.
final adminOverviewProvider = FutureProvider.autoDispose<AdminOverview>((
  ref,
) async {
  final api = ref.watch(apiProvider);
  final now = ref.watch(clockProvider)();
  Future<T?> optional<T>(Future<T> call) async {
    try {
      return await call;
    } on ApiException catch (e) {
      if (e.statusCode == 404) return null;
      rethrow;
    }
  }

  final jobsCall = api.getAdminJobs();
  final usersCall = optional(api.listUsers());
  final invitesCall = optional(api.listInvites());
  final plannerCall = optional(api.getPlannerStatus());
  final jobs = await jobsCall;
  final users = await usersCall;
  final invites = await invitesCall;
  final planner = await plannerCall;
  return AdminOverview(
    jobs: [
      for (final k in jobs.kinds) AdminJobRow.fromHealth(k),
      if (planner != null) AdminJobRow.planner(planner),
    ],
    users: [
      for (final u in users?.users ?? const <AdminUser>[])
        AdminUserRow.fromUser(u, now),
    ],
    invites: [
      for (final v in invites?.invites ?? const <AdminInvite>[])
        AdminInviteRow.fromInvite(v, now),
    ],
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
  String? _inviteId;
  bool _creating = false;
  bool _failed = false;

  /// The invites being revoked, by id, left out of the list until it is read again.
  final _revoking = <String>{};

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
      if (!mounted) return;
      setState(() {
        _invite = invite.code;
        _inviteId = invite.id;
      });
      ref.invalidate(adminOverviewProvider);
    } on Object {
      if (mounted) setState(() => _failed = true);
    } finally {
      if (mounted) setState(() => _creating = false);
    }
  }

  Future<void> _revoke(String id) async {
    if (!_revoking.add(id)) return;
    setState(() {});
    try {
      await ref.read(apiProvider).revokeInvite(id);
    } on Object {
      // Used meanwhile, or already gone: the list read again says which.
    }
    ref.invalidate(adminOverviewProvider);
    await ref
        .read(adminOverviewProvider.future)
        .catchError((_) => const AdminOverview());
    if (mounted) setState(() => _revoking.remove(id));
  }

  @override
  Widget build(BuildContext context) {
    final overview = ref.watch(adminOverviewProvider).value;
    if (overview == null) return const Scaffold();
    // The invite just created shows once, with its code, above the list rather than in it.
    final hidden = {..._revoking, ?_inviteId};
    return AdminScreen(
      overview: AdminOverview(
        jobs: overview.jobs,
        users: overview.users,
        invites: [
          for (final v in overview.invites)
            if (!hidden.contains(v.id)) v,
        ],
      ),
      newInvite: _invite,
      creating: _creating,
      createFailed: _failed,
      onCreateInvite: _create,
      onCopy: (code) => Clipboard.setData(ClipboardData(text: code)),
      onShare: (code) =>
          SharePlus.instance.share(ShareParams(text: inviteMessage(code))),
      onRevoke: _revoke,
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

  /// Revokes an open invite, given its id; null leaves Revoke out.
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
                    leading: SettingsAvatar(u.name ?? u.email),
                    title: u.name ?? u.email,
                    badge: u.admin ? 'Admin' : null,
                    subtitle: u.name == null ? null : u.email,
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
                          onRevoke: v.open && v.id != null && onRevoke != null
                              ? () => onRevoke!(v.id!)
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

/// An invite in the list: its code in Space Grotesk (or what became of it), what became of it, and Revoke while it is open.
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
                  invite.title,
                  style: invite.isCode
                      ? SettingsText.numerals(
                          c,
                          weight: FontWeight.w600,
                          tracking: 0.08,
                          color: invite.open ? c.ink : c.inkMuted,
                        )
                      : SettingsText.title(
                          c,
                          color: invite.open ? null : c.inkMuted,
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
              semanticLabel: invite.isCode
                  ? 'Revoke invite ${invite.title}'
                  : 'Revoke invite, ${invite.detail}',
              padding: EdgeInsets.zero,
              onTap: onRevoke,
            ),
          ],
        ],
      ),
    );
  }
}
