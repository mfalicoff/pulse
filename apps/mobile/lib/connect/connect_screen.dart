import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse_health/pulse_health.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../routines/routes.dart';
import '../theme/pulse_theme.dart';
import '../settings/settings_ui.dart';
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'connect_data.dart';
import 'garmin_key_sheet.dart';

/// How long the baselines take to calibrate, in days of data (scoring.md: "First 14 days: calibrating").
const calibrationDays = 14;

/// The health store's name on [platform]: Health Connect on Android, Apple Health on iOS.
String healthStoreName(TargetPlatform platform) =>
    platform == TargetPlatform.iOS ? 'Apple Health' : 'Health Connect';

/// Where the baselines are, from the Garmin history: the day of the calibration [now] is on, and the day it ends.
/// Null when there is no history, or 14 days of it already.
({int day, DateTime ready})? calibration(String? historyFrom, DateTime now) {
  final from = historyFrom == null ? null : DateTime.tryParse(historyFrom);
  if (from == null) return null;
  final start = DateTime(from.year, from.month, from.day);
  final today = DateTime(now.year, now.month, now.day);
  // Whole calendar days, counted in UTC so a daylight-saving change doesn't drop one.
  final days =
      DateTime.utc(
        today.year,
        today.month,
        today.day,
      ).difference(DateTime.utc(start.year, start.month, start.day)).inDays +
      1;
  if (days < 1 || days >= calibrationDays) return null;
  return (
    day: days,
    ready: DateTime(start.year, start.month, start.day + calibrationDays),
  );
}

/// When the last sync finished, relative to [now]: `just now`, `6 min ago`, `3 hours ago` or `2 days ago`.
String agoLabel(DateTime at, DateTime now) {
  final ago = now.difference(at);
  String n(int count, String unit) =>
      '$count $unit${count == 1 ? '' : 's'} ago';
  if (ago.inMinutes < 1) return 'just now';
  if (ago.inMinutes < 60) return '${ago.inMinutes} min ago';
  if (ago.inHours < 24) return n(ago.inHours, 'hour');
  return n(ago.inDays, 'day');
}

const _monthNames = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

/// Connect data, loaded from the server and the phone.
class ConnectRoute extends ConsumerWidget {
  const ConnectRoute({super.key, this.explain = false});

  /// Opens with every permission's explanation showing.
  final bool explain;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final state = ref.watch(connectProvider).value;
    if (state == null) return const Scaffold();
    final controller = ref.read(connectProvider.notifier);
    return ConnectScreen(
      state: state,
      now: ref.watch(clockProvider)(),
      explain: explain,
      onGarmin: () => showGarminKeySheet(
        context,
        status: state.garmin ?? const GarminStatus(connected: false),
        now: ref.read(clockProvider)(),
        save: controller.saveGarminKey,
        disconnect: controller.disconnectGarmin,
      ),
      onRequest: controller.requestHealth,
      onRoutines: () => context.push(RoutineRoutes.list),
      onContinue: () => context.go('/'),
    );
  }
}

/// Connect data (the `connect` card): the sources, the phone's health permissions, the calibration and what Pulse
/// knows about the person.
class ConnectScreen extends StatefulWidget {
  const ConnectScreen({
    super.key,
    required this.state,
    required this.now,
    this.explain = false,
    this.onGarmin,
    this.onRequest,
    this.onRoutines,
    this.onContinue,
  });

  final ConnectState state;
  final DateTime now;

  /// Whether every permission's explanation starts open.
  final bool explain;

  /// Opens the Garmin key sheet.
  final VoidCallback? onGarmin;

  /// Asks the phone for these types.
  final ValueChanged<Set<HealthDataType>>? onRequest;
  final VoidCallback? onRoutines;
  final VoidCallback? onContinue;

  @override
  State<ConnectScreen> createState() => _ConnectScreenState();
}

class _ConnectScreenState extends State<ConnectScreen> {
  late final Set<HealthPermission> _open = widget.explain
      ? HealthPermission.values.toSet()
      : {};

  @override
  Widget build(BuildContext context) {
    final s = widget.state;
    final c = context.pulseColors;
    final store = healthStoreName(Theme.of(context).platform);
    final calibrating = calibration(s.garmin?.historyFrom, widget.now);
    return PulsePage(
      back: 'Back',
      onBack: () => goBack(context, '/'),
      title: 'Connect your data',
      lede: 'Pulse works with one source and gets sharper with each one you add. Nothing is shared or sold.',
      footer: PulseButton(label: 'Continue', onPressed: widget.onContinue),
      children: [
        if (calibrating != null) _CalibrationCard(calibrating),
        PulseSection(
          title: 'Sources',
          child: PulseListCard(
            children: [
              _garminRow(c),
              _healthRow(c, store),
              _macroFactorRow(c, store),
              _SourceRow(
                icon: PulseIcon.train,
                tile: (c) => c.muscleSoft,
                tint: (c) => c.muscle,
                title: 'MacroFactor Workouts',
                subtitle:
                    '${_routines(s.routines)} · tap to log until set sync is available',
                status: _Pill(
                  'Routines',
                  ink: (c) => c.stateMid,
                  fill: (c) => c.fuelSoft,
                ),
                onTap: widget.onRoutines,
              ),
              _SourceRow(
                icon: PulseIcon.plus,
                tile: (c) => c.surface2,
                tint: (c) => c.ink,
                title: 'Check-ins',
                subtitle: 'Soreness, energy, alcohol, illness',
                status: _Pill('Daily', ink: (c) => c.inkMuted),
              ),
            ],
          ),
        ),
        if (s.health.available)
          PulseSection(
            title: '$store permissions',
            child: _PermissionList(
              access: s.health,
              open: _open,
              onToggle: (p) => setState(
                () => _open.contains(p) ? _open.remove(p) : _open.add(p),
              ),
              onRequest: widget.onRequest,
            ),
          ),
        if (_about(s) case final rows when rows.isNotEmpty)
          PulseSection(
            title: 'About you',
            child: _AboutList(rows: rows),
          ),
      ],
    );
  }

  static List<(Widget, String, String, String, String)> _about(
    ConnectState s,
  ) => [
    if (s.bodyWeightKg case final kg?)
      (
        const PulseIconView(PulseIcon.scale),
        'Body weight',
        s.bodyWeightSource == null
            ? 'Your latest weigh-in'
            : 'From ${s.bodyWeightSource}',
        (s.pounds ? kg * 2.20462262 : kg).toStringAsFixed(1),
        s.pounds ? 'lb' : 'kg',
      ),
    if (s.maxHr case final bpm?)
      (
        const PulseIconView(PulseIcon.heart),
        'Max heart rate',
        'From your running zones',
        '$bpm',
        'bpm',
      ),
    if (s.sleepGoal case final goal?)
      (
        const DraftIconView(DraftIcon.clock),
        'Sleep goal',
        'Pulse adjusts it nightly',
        '${goal.inHours}:${(goal.inMinutes % 60).toString().padLeft(2, '0')}',
        'base',
      ),
  ];

  static String _routines(int? count) => switch (count) {
    null || 0 => 'Your program\'s routines',
    1 => '1 routine from your program',
    _ => '$count routines from your program',
  };

  Widget _garminRow(PulseColors c) {
    final garmin = widget.state.garmin;
    const what = 'HRV, sleep, heart rate, activities';
    final connected = garmin?.connected ?? false;
    final synced = garmin?.lastSyncedAt;
    final expiry = garmin?.key?.expiry;
    return _SourceRow(
      icon: PulseIcon.heart,
      tile: (c) => c.recoverySoft,
      tint: (c) => c.recovery,
      title: 'Garmin Connect',
      subtitle: connected && synced != null
          ? '$what · synced ${agoLabel(synced, widget.now)}'
          : what,
      status: !connected
          ? _Pill.action('Add key')
          : expiry == GarminKeyExpiry.expired
          ? _Pill(
              'Key expired',
              ink: (c) => c.stateLow,
              fill: (c) => c.muscleSoft,
            )
          : expiry == GarminKeyExpiry.expiring
          ? _Pill(
              'Key expiring',
              ink: (c) => c.stateMid,
              fill: (c) => c.fuelSoft,
            )
          : _Pill.connected(),
      onTap: widget.onGarmin,
    );
  }

  Widget _healthRow(PulseColors c, String store) {
    final health = widget.state.health;
    final (status, onTap) = switch (health.status) {
      HealthStoreStatus.unavailable => (
        _Pill('Not on this phone', ink: (c) => c.inkMuted),
        null,
      ),
      HealthStoreStatus.updateRequired => (
        _Pill('Needs an update', ink: (c) => c.inkMuted),
        null,
      ),
      HealthStoreStatus.available when health.connected => (
        _Pill.connected(),
        null,
      ),
      HealthStoreStatus.available => (
        _Pill.action('Connect'),
        _request(HealthPermission.everyday),
      ),
    };
    return _SourceRow(
      icon: PulseIcon.sync,
      tile: (c) => c.sleepSoft,
      tint: (c) => c.sleep,
      title: store,
      subtitle: 'Steps, weight, nutrition from other apps',
      status: status,
      onTap: onTap,
    );
  }

  Widget _macroFactorRow(PulseColors c, String store) {
    final s = widget.state;
    final viaStore =
        s.health.available &&
        s.health.granted.contains(HealthDataType.nutrition);
    final connected = s.macroFactorConnected;
    return _SourceRow(
      icon: PulseIcon.fuel,
      tile: (c) => c.fuelSoft,
      tint: (c) => c.fuel,
      title: 'MacroFactor',
      subtitle: !viaStore && s.lastImport != null
          ? s.lastImport!.summary
          : 'Food and weight via $store',
      status: connected
          ? _Pill.connected()
          : s.health.available
          ? _Pill.action('Connect')
          : null,
      onTap: connected || !s.health.available
          ? null
          : _request(HealthPermission.macroFactor),
    );
  }

  VoidCallback? _request(Set<HealthDataType> types) =>
      widget.onRequest == null ? null : () => widget.onRequest!(types);
}

/// "Calibrating baselines": the day of 14 and when the baselines are ready.
class _CalibrationCard extends StatelessWidget {
  const _CalibrationCard(this.calibration);

  final ({int day, DateTime ready}) calibration;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final ready = calibration.ready;
    final share = calibration.day / calibrationDays;
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              const Expanded(child: PulseOverline('Calibrating baselines')),
              Text(
                'Day ${calibration.day} of $calibrationDays',
                style: PulseTextStyle.metric.style.copyWith(
                  fontSize: 15,
                  height: 22 / 15,
                  fontWeight: FontWeight.w600,
                  fontVariations: const [FontVariation('wght', 600)],
                  color: c.ink,
                ),
              ),
            ],
          ),
          const SizedBox(height: PulseSpacing.space3),
          Semantics(
            label: 'Day ${calibration.day} of $calibrationDays of calibration',
            child: Container(
              height: 10,
              decoration: BoxDecoration(
                color: c.surface2,
                borderRadius: BorderRadius.circular(PulseRadius.pill),
              ),
              alignment: Alignment.centerLeft,
              child: FractionallySizedBox(
                widthFactor: share,
                heightFactor: 1,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(PulseRadius.pill),
                    gradient: LinearGradient(colors: [c.recovery, c.sleep]),
                  ),
                ),
              ),
            ),
          ),
          const SizedBox(height: 10),
          Text(
            'Recovery and sleep are calibrating. Strain targets and learned correlations unlock on '
            '${ready.day} ${_monthNames[ready.month - 1]}.',
            style: PulseSection.noteStyle(c, 13),
          ),
        ],
      ),
    );
  }
}

/// A source: its coloured tile, its name over what it brings, and its status pill.
class _SourceRow extends StatelessWidget {
  const _SourceRow({
    required this.icon,
    required this.tile,
    required this.tint,
    required this.title,
    required this.subtitle,
    this.status,
    this.onTap,
  });

  final PulseIcon icon;
  final Color Function(PulseColors c) tile;
  final Color Function(PulseColors c) tint;
  final String title;
  final String subtitle;
  final Widget? status;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return PulseRow(
      onTap: onTap,
      children: [
        Container(
          width: 40,
          height: 40,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: tile(c),
            borderRadius: BorderRadius.circular(12),
          ),
          child: PulseIconView(icon, size: 20, color: tint(c)),
        ),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(title, style: PulseRowText.titleStyle(c)),
              Text(subtitle, style: PulseSection.noteStyle(c, 13)),
            ],
          ),
        ),
        ?status,
      ],
    );
  }
}

/// A source's status: 13 points, semibold, in a pill 12 points wide of its text.
class _Pill extends StatelessWidget {
  const _Pill(this.label, {required this.ink, this.fill});

  /// "Connected", in `recovery` on `recovery-soft`.
  factory _Pill.connected() =>
      _Pill('Connected', ink: (c) => c.recovery, fill: (c) => c.recoverySoft);

  /// Something to do, such as "Add key": `ink` on `surface-2`.
  factory _Pill.action(String label) =>
      _Pill(label, ink: (c) => c.ink, fill: (c) => c.surface2);

  final String label;
  final Color Function(PulseColors c) ink;
  final Color Function(PulseColors c)? fill;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 12),
      decoration: BoxDecoration(
        color: fill?.call(c),
        borderRadius: BorderRadius.circular(PulseRadius.pill),
      ),
      child: Text(
        label,
        maxLines: 1,
        style: PulseTextStyle.body.style.copyWith(
          fontSize: 13,
          height: 22 / 13,
          fontWeight: FontWeight.w600,
          fontVariations: const [FontVariation('wght', 600)],
          color: ink(c),
        ),
      ),
    );
  }
}

/// The health permissions: each kind of data and whether it is allowed. A tap opens what Pulse uses it for, with
/// a way to allow it when it isn't.
class _PermissionList extends StatelessWidget {
  const _PermissionList({
    required this.access,
    required this.open,
    required this.onToggle,
    this.onRequest,
  });

  final HealthAccess access;
  final Set<HealthPermission> open;
  final ValueChanged<HealthPermission> onToggle;
  final ValueChanged<Set<HealthDataType>>? onRequest;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final text = PulseTextStyle.body.style.copyWith(
      fontSize: 14,
      height: 22 / 14,
      color: c.ink,
    );
    return PulseCard(
      padding: const EdgeInsets.symmetric(
        horizontal: PulseSpacing.space4,
        vertical: PulseSpacing.space1,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, p) in HealthPermission.values.indexed) ...[
            if (i > 0) const PulseDivider(),
            _permission(c, text, p),
          ],
        ],
      ),
    );
  }

  Widget _permission(PulseColors c, TextStyle text, HealthPermission p) {
    final state = access.stateOf(p);
    final expanded = open.contains(p);
    return Semantics(
      button: true,
      expanded: expanded,
      label: '${p.label}: ${state.label}',
      excludeSemantics: !expanded,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => onToggle(p),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(child: Text(p.label, style: text)),
                  const SizedBox(width: PulseSpacing.space3),
                  Text(
                    state.label,
                    style: text.copyWith(
                      color: state == PermissionState.allowed
                          ? c.recovery
                          : c.inkMuted,
                    ),
                  ),
                ],
              ),
              if (expanded) ...[
                Text(
                  p.why,
                  style: PulseRowText.subStyle(c).copyWith(height: 18 / 13),
                ),
                if (state != PermissionState.allowed && onRequest != null)
                  Semantics(
                    button: true,
                    label: 'Allow ${p.label}',
                    excludeSemantics: true,
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: () => onRequest!(p.types),
                      child: Padding(
                        padding: const EdgeInsets.only(
                          top: PulseSpacing.space2,
                        ),
                        child: Text(
                          'Allow',
                          style: text.copyWith(
                            fontWeight: FontWeight.w600,
                            fontVariations: const [FontVariation('wght', 600)],
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// What Pulse knows about the person: an icon, the name over where it comes from, the value over its unit.
class _AboutList extends StatelessWidget {
  const _AboutList({required this.rows});

  /// Each row's icon, name, where it comes from, value and unit.
  final List<(Widget, String, String, String, String)> rows;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final sub = PulseRowText.subStyle(c).copyWith(height: 18 / 13);
    return PulseCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, (icon, title, source, value, unit))
              in rows.indexed) ...[
            if (i > 0) const PulseDivider(),
            Padding(
              padding: const EdgeInsets.symmetric(
                vertical: PulseSpacing.space3,
                horizontal: PulseSpacing.space4,
              ),
              child: Row(
                children: [
                  SettingsIconTile(icon: icon),
                  const SizedBox(width: PulseSpacing.space3),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(title, style: PulseRowText.titleStyle(c)),
                        Text(source, style: sub),
                      ],
                    ),
                  ),
                  const SizedBox(width: PulseSpacing.space3),
                  Column(
                    crossAxisAlignment: CrossAxisAlignment.end,
                    children: [
                      Text(
                        value,
                        style: PulseTextStyle.metric.style.copyWith(
                          fontSize: 15,
                          height: 22 / 15,
                          fontWeight: FontWeight.w600,
                          fontVariations: const [FontVariation('wght', 600)],
                          color: c.ink,
                        ),
                      ),
                      Text(unit, style: sub),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}
