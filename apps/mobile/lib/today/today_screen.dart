import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../notifications/inbox_data.dart';
import '../notifications/inbox_screen.dart';
import '../routines/routines_data.dart' show problemMessage;
import '../scores/score_routes.dart';
import '../settings/routes.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../train/train_routes.dart';
import '../train/train_screen.dart' show numStyle, sansStyle;
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_tab_bar.dart';
import '../workouts/workout_routes.dart';
import 'today_data.dart';

/// A domain's full colour and its soft tint.
(Color, Color) domainColors(PulseColors colors, TodayDomain domain) =>
    switch (domain) {
      TodayDomain.recovery => (colors.recovery, colors.recoverySoft),
      TodayDomain.strain => (colors.strain, colors.strainSoft),
      TodayDomain.sleep => (colors.sleep, colors.sleepSoft),
      TodayDomain.fuel => (colors.fuel, colors.fuelSoft),
      TodayDomain.muscle => (colors.muscle, colors.muscleSoft),
    };

/// Today, the home screen, loading the day from the server (or the cached one offline).
class TodayRoute extends ConsumerWidget {
  const TodayRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final value = ref.watch(todayProvider);
    Future<void> refresh() async {
      ref
        ..invalidate(todayProvider)
        ..invalidate(inboxUnreadProvider);
      await ref.read(todayProvider.future).then((_) {}, onError: (_) {});
    }

    return TodayScreen(
      view: value.value,
      now: ref.watch(clockProvider)(),
      unread: ref.watch(inboxUnreadProvider).value ?? false,
      onInbox: () async {
        await GoRouter.maybeOf(context)?.push<void>(InboxRoutes.inbox);
        // Opened or marked read there: read the dot again.
        ref.invalidate(inboxUnreadProvider);
      },
      error: value.hasError && !value.isLoading ? value.error : null,
      onRetry: () => ref.invalidate(todayProvider),
      onRefresh: refresh,
      onSync: () async {
        try {
          await ref.read(apiProvider).requestGarminSync();
        } on ApiException {
          // No Garmin key (409): the day still refreshes from the phone's data.
        } on NetworkException {
          // Offline: the refresh shows the cached day.
        }
        await refresh();
      },
    );
  }
}

/// Today (the today card): the recovery hero, the strain, sleep, fuel and muscle tiles, the insights and the day's
/// timeline. Built from [view]; with none it shows [error] or a spinner.
class TodayScreen extends StatelessWidget {
  const TodayScreen({
    super.key,
    required this.view,
    this.now,
    this.error,
    this.onRetry,
    this.onRefresh,
    this.onSync,
    this.unread = false,
    this.onInbox,
  });

  final TodayView? view;

  /// Whether a notification is unread: the dot on the bell.
  final bool unread;

  /// The bell: opens the inbox.
  final VoidCallback? onInbox;

  /// The phone's time, for the date above the title while nothing has loaded.
  final DateTime? now;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  /// The sync button: asks the server for a Garmin sync, then reloads the day.
  final Future<void> Function()? onSync;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final view = this.view;
    final error = this.error;
    final date = view?.date ?? now;
    final children = <Widget>[
      _Header(
        date: date == null ? null : longDate(date),
        syncLabel: view?.syncLabel,
        onSync: onSync,
        unread: unread,
        onInbox:
            onInbox ?? () => GoRouter.maybeOf(context)?.push(InboxRoutes.inbox),
      ),
      if (view != null) ..._content(context, view),
      if (view == null && error != null) ...[
        PulseBanner.error(
          title: "Couldn't load today",
          message: problemMessage(error),
        ),
        PulseButton(
          label: 'Try again',
          kind: PulseButtonKind.secondary,
          onPressed: onRetry,
        ),
      ],
      if (view == null && error == null)
        Center(
          child: SizedBox.square(
            dimension: PulseSpacing.space5,
            child: CircularProgressIndicator(
              strokeWidth: 2,
              color: colors.inkMuted,
            ),
          ),
        ),
    ];
    Widget scroll = SingleChildScrollView(
      physics: const AlwaysScrollableScrollPhysics(),
      padding: EdgeInsets.fromLTRB(
        PulseSpacing.space4,
        math.max(56, padding.top + PulseSpacing.space2),
        PulseSpacing.space4,
        PulseTabBar.clearance + padding.bottom,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, child) in children.indexed) ...[
            if (i > 0) const SizedBox(height: PulseSpacing.space6),
            child,
          ],
        ],
      ),
    );
    if (onRefresh case final onRefresh?) {
      scroll = RefreshIndicator(
        onRefresh: onRefresh,
        color: colors.ink,
        backgroundColor: colors.surface1,
        child: scroll,
      );
    }
    return Scaffold(
      body: Stack(
        children: [
          Positioned.fill(child: scroll),
          Positioned(
            left: 0,
            right: 0,
            bottom: PulseSpacing.space4 + padding.bottom,
            child: const Center(child: PulseTabBar(current: PulseTab.today)),
          ),
        ],
      ),
    );
  }

  List<Widget> _content(BuildContext context, TodayView view) {
    void open(String route) => GoRouter.maybeOf(context)?.push(route);
    // The score details open on the day shown, which offline can be an earlier day.
    final d = view.date;
    final day =
        '${d.year.toString().padLeft(4, '0')}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';
    void score(String path) => open(ScoreRoutes.on(path, day));
    return [
      _RecoveryCard(
        hero: view.recovery,
        onTap: () => score(ScoreRoutes.recovery),
      ),
      _Tiles(
        view: view,
        onStrain: () => score(ScoreRoutes.strain),
        onSleep: () => score(ScoreRoutes.sleep),
        onMuscles: () => GoRouter.maybeOf(context)?.go(TrainRoutes.train),
      ),
      if (view.insights.isNotEmpty)
        _Section(
          title: 'For you',
          children: [
            for (final insight in view.insights)
              _InsightCard(
                insight: insight,
                onAction: switch (insight.route) {
                  final route? => () => open(route),
                  null => null,
                },
              ),
          ],
        ),
      _Section(
        title: 'Timeline',
        action: 'Log workout',
        onAction: () => open(TrainRoutes.log()),
        children: [
          _Timeline(
            entries: view.timeline,
            onActivity: (id) => open(WorkoutRoutes.detail(id, day)),
          ),
        ],
      ),
    ];
  }
}

class _Header extends StatelessWidget {
  const _Header({
    this.date,
    this.syncLabel,
    this.onSync,
    this.unread = false,
    this.onInbox,
  });

  final String? date;
  final String? syncLabel;
  final Future<void> Function()? onSync;
  final bool unread;
  final VoidCallback? onInbox;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final date = this.date;
    final syncLabel = this.syncLabel;
    // The buttons sit at the bottom right, beside the title: the date above runs the full width under none of them.
    return Stack(
      children: [
        SizedBox(
          width: double.infinity,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (date != null) PulseOverline(date),
              const SizedBox(height: PulseSpacing.space1),
              Semantics(
                header: true,
                child: Text(
                  'Today',
                  style: PulseTextStyle.titleL.style.copyWith(
                    color: colors.ink,
                  ),
                ),
              ),
            ],
          ),
        ),
        Positioned(
          right: 0,
          bottom: 0,
          child: Row(
            children: [
              if (syncLabel != null) ...[
                Text(syncLabel, style: sansStyle(colors.inkMuted, size: 13)),
                const SizedBox(width: PulseSpacing.space2),
              ],
              _SyncButton(onSync: onSync),
              const SizedBox(width: PulseSpacing.space2),
              _SquareButton(
                label: unread ? 'Inbox, unread notifications' : 'Inbox',
                onTap: onInbox,
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    const DraftIconView(DraftIcon.bell, size: 20),
                    if (unread)
                      // An 8-point dot 10 points from the button's top and 11 from its right, in a 2-point ring of
                      // the button's fill; the icon sits 12 points in on each side.
                      Positioned(
                        top: -4,
                        right: -3,
                        child: Container(
                          width: 12,
                          height: 12,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: context.pulseColors.ink,
                            border: Border.all(
                              color: context.pulseColors.surface2,
                              width: 2,
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: PulseSpacing.space2),
              _SquareButton(
                label: 'Settings',
                onTap: () =>
                    GoRouter.maybeOf(context)?.push(SettingsRoutes.settings),
                child: const DraftIconView(DraftIcon.gear, size: 20),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

/// A 44-point `surface-2` button with a 20-point icon.
class _SquareButton extends StatelessWidget {
  const _SquareButton({required this.label, required this.child, this.onTap});

  final String label;
  final Widget child;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          width: 44,
          height: 44,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
          ),
          child: IconTheme.merge(
            data: IconThemeData(color: colors.ink),
            child: child,
          ),
        ),
      ),
    );
  }
}

/// Sync now: the icon turns while the sync runs (a static icon under reduced motion).
class _SyncButton extends StatefulWidget {
  const _SyncButton({this.onSync});

  final Future<void> Function()? onSync;

  @override
  State<_SyncButton> createState() => _SyncButtonState();
}

class _SyncButtonState extends State<_SyncButton>
    with SingleTickerProviderStateMixin {
  late final _turn = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1200),
  );
  bool _syncing = false;

  @override
  void dispose() {
    _turn.dispose();
    super.dispose();
  }

  Future<void> _sync() async {
    final onSync = widget.onSync;
    if (onSync == null || _syncing) return;
    setState(() => _syncing = true);
    if (context.pulseMotion.ambient) _turn.repeat();
    try {
      await onSync();
    } finally {
      if (mounted) {
        _turn
          ..stop()
          ..reset();
        setState(() => _syncing = false);
      }
    }
  }

  @override
  Widget build(BuildContext context) => _SquareButton(
    label: _syncing ? 'Syncing' : 'Sync now',
    onTap: _sync,
    child: RotationTransition(
      turns: _turn,
      child: const PulseIconView(PulseIcon.sync, size: 20),
    ),
  );
}

/// A score ring, or with [gauge] Strain's 270° arc gauge, filling from 0 to [fill] (a spring, or at once under reduced motion).
class ScoreRing extends StatelessWidget {
  const ScoreRing({
    super.key,
    required this.size,
    required this.radius,
    required this.stroke,
    required this.fill,
    required this.color,
    this.gauge = false,
  });

  final double size;
  final double radius;
  final double stroke;

  /// 0–1: of the ring, or of the gauge's arc.
  final double fill;
  final Color color;
  final bool gauge;

  @override
  Widget build(BuildContext context) {
    final motion = context.pulseMotion;
    final track = context.pulseColors.surface2;
    Widget paint(double value) => CustomPaint(
      size: Size.square(size),
      painter: _RingPainter(
        radius: radius,
        stroke: stroke,
        fill: value,
        color: color,
        track: track,
        gauge: gauge,
      ),
    );
    if (motion.reduced) return paint(fill);
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: fill),
      duration: motion.duration(PulseDurations.reveal),
      curve: motion.curve(PulseCurves.spring),
      builder: (context, value, _) => paint(value),
    );
  }
}

class _RingPainter extends CustomPainter {
  const _RingPainter({
    required this.radius,
    required this.stroke,
    required this.fill,
    required this.color,
    required this.track,
    required this.gauge,
  });

  final double radius;
  final double stroke;
  final double fill;
  final Color color;
  final Color track;
  final bool gauge;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Rect.fromCircle(
      center: size.center(Offset.zero),
      radius: radius,
    );
    Paint line(Color color, StrokeCap cap) => Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke
      ..strokeCap = cap
      ..color = color;
    // The gauge opens at the bottom: it runs 270° clockwise from the lower left.
    final start = gauge ? math.pi * 3 / 4 : -math.pi / 2;
    final whole = gauge ? math.pi * 3 / 2 : math.pi * 2;
    if (gauge) {
      canvas.drawArc(rect, start, whole, false, line(track, StrokeCap.round));
    } else {
      canvas.drawCircle(rect.center, radius, line(track, StrokeCap.butt));
    }
    final sweep = whole * fill.clamp(0, 1);
    if (sweep <= 0) return;
    canvas.drawArc(rect, start, sweep, false, line(color, StrokeCap.round));
  }

  @override
  bool shouldRepaint(_RingPainter old) =>
      old.fill != fill ||
      old.color != color ||
      old.track != track ||
      old.radius != radius ||
      old.stroke != stroke ||
      old.gauge != gauge;
}

class _RecoveryCard extends StatelessWidget {
  const _RecoveryCard({required this.hero, this.onTap});

  final RecoveryHero hero;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final score = hero.score;
    return Semantics(
      label: score == null
          ? 'Recovery: ${hero.title}'
          : 'Recovery $score. ${hero.title}',
      container: true,
      button: onTap != null,
      onTap: onTap,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: PulseCard(
          radius: PulseRadius.xl,
          padding: const EdgeInsets.fromLTRB(20, 24, 20, 20),
          child: Column(
            children: [
              SizedBox.square(
                dimension: 220,
                child: Stack(
                  children: [
                    if (score != null)
                      Positioned.fill(child: _Glow(color: colors.recovery)),
                    ScoreRing(
                      size: 220,
                      radius: 102,
                      stroke: 16,
                      fill: (score ?? 0) / 100,
                      color: colors.recovery,
                    ),
                    Positioned.fill(
                      child: ExcludeSemantics(
                        child: Column(
                          mainAxisAlignment: MainAxisAlignment.center,
                          children: [
                            const PulseOverline('Recovery'),
                            Text(
                              score?.toString() ?? '–',
                              style: numStyle(
                                score == null
                                    ? colors.inkMuted
                                    : colors.recovery,
                                size: 64,
                                height: 64,
                                semibold: true,
                              ).copyWith(letterSpacing: -64 * 0.03),
                            ),
                            Text(
                              hero.title,
                              style: sansStyle(
                                colors.inkMuted,
                                size: 13,
                                height: 22,
                                weight: 500,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: PulseSpacing.space5),
              Row(
                children: [
                  for (final (i, stat) in hero.stats.indexed) ...[
                    if (i > 0) const SizedBox(width: PulseSpacing.space2),
                    Expanded(child: _Stat(stat: stat)),
                  ],
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The soft glow behind the hero ring, breathing while ambient motion runs.
class _Glow extends StatefulWidget {
  const _Glow({required this.color});

  final Color color;

  @override
  State<_Glow> createState() => _GlowState();
}

class _GlowState extends State<_Glow> with SingleTickerProviderStateMixin {
  late final _breath = AnimationController(
    vsync: this,
    duration: PulseDurations.ambient ~/ 2,
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (context.pulseMotion.ambient) {
      if (!_breath.isAnimating) _breath.repeat(reverse: true);
    } else {
      _breath
        ..stop()
        ..value = 0;
    }
  }

  @override
  void dispose() {
    _breath.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: _breath,
    builder: (context, child) {
      final t = Curves.easeInOut.transform(_breath.value);
      return Transform.scale(
        scale: 1 + 0.08 * t,
        child: Opacity(opacity: 0.16 + 0.10 * t, child: child),
      );
    },
    child: Padding(
      padding: const EdgeInsets.all(30),
      child: ImageFiltered(
        imageFilter: ui.ImageFilter.blur(
          sigmaX: 30,
          sigmaY: 30,
          tileMode: TileMode.decal,
        ),
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: widget.color,
            shape: BoxShape.circle,
          ),
        ),
      ),
    ),
  );
}

class _Stat extends StatelessWidget {
  const _Stat({required this.stat});

  final RecoveryStat stat;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final change = stat.change;
    final label = sansStyle(colors.inkMuted, size: 12, height: 16);
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 4),
      decoration: BoxDecoration(
        color: colors.surface2,
        borderRadius: BorderRadius.circular(PulseRadius.md),
      ),
      child: Column(
        children: [
          Text(
            stat.value,
            maxLines: 1,
            style: numStyle(colors.ink, size: 18, height: 22, semibold: true),
          ),
          Text.rich(
            TextSpan(
              text: stat.label,
              children: [
                if (change != null)
                  TextSpan(
                    text: ' ${change.text}',
                    style: label.copyWith(
                      color: change.good ? colors.recovery : colors.stateLow,
                    ),
                  ),
              ],
            ),
            maxLines: 1,
            style: label,
          ),
        ],
      ),
    );
  }
}

class _Tiles extends StatelessWidget {
  const _Tiles({
    required this.view,
    this.onStrain,
    this.onSleep,
    this.onMuscles,
  });

  final TodayView view;
  final VoidCallback? onStrain;
  final VoidCallback? onSleep;
  final VoidCallback? onMuscles;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    Widget row(Widget a, Widget b) => Row(
      children: [
        Expanded(child: a),
        const SizedBox(width: PulseSpacing.space3),
        Expanded(child: b),
      ],
    );
    return Column(
      children: [
        row(
          _Tile(
            title: 'Strain',
            tile: view.strain,
            color: colors.strain,
            gauge: true,
            onTap: onStrain,
          ),
          _Tile(
            title: 'Sleep',
            tile: view.sleep,
            color: colors.sleep,
            onTap: onSleep,
          ),
        ),
        const SizedBox(height: PulseSpacing.space3),
        row(
          _Tile(title: 'Fuel', tile: view.fuel, color: colors.fuel),
          _Tile(
            title: 'Muscles',
            tile: view.muscles,
            color: colors.muscle,
            onTap: onMuscles,
          ),
        ),
      ],
    );
  }
}

class _Tile extends StatelessWidget {
  const _Tile({
    required this.title,
    required this.tile,
    required this.color,
    this.gauge = false,
    this.onTap,
  });

  final String title;
  final ScoreTile tile;
  final Color color;
  final bool gauge;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final caption = tile.caption;
    Widget card = PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          PulseOverline(title),
          const SizedBox(height: PulseSpacing.space2),
          Row(
            children: [
              ScoreRing(
                size: 64,
                radius: 27,
                stroke: 8,
                fill: tile.fill,
                color: color,
                gauge: gauge,
              ),
              const SizedBox(width: PulseSpacing.space3),
              Flexible(
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: AlignmentDirectional.centerStart,
                  child: Text(
                    tile.value,
                    style: numStyle(
                      tile.value == '–' ? colors.inkMuted : color,
                      size: 32,
                      height: 36,
                      semibold: true,
                    ),
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: PulseSpacing.space2),
          Text(
            caption ?? '',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: sansStyle(colors.inkMuted, size: 13, height: 18),
          ),
        ],
      ),
    );
    card = Semantics(
      container: true,
      button: onTap != null,
      label: '$title ${tile.value}. ${caption ?? ''}',
      excludeSemantics: true,
      child: card,
    );
    if (onTap == null) return card;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: card,
    );
  }
}

/// A section: its 20-point heading (with a link at the right), then its cards 12 points apart.
class _Section extends StatelessWidget {
  const _Section({
    required this.title,
    required this.children,
    this.action,
    this.onAction,
  });

  final String title;
  final List<Widget> children;
  final String? action;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final action = this.action;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Semantics(
                header: true,
                child: Text(
                  title,
                  style: sansStyle(
                    colors.ink,
                    size: 20,
                    height: 26,
                    weight: 600,
                  ),
                ),
              ),
            ),
            if (action != null)
              Semantics(
                button: true,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: onAction,
                  child: Text(
                    action,
                    style: sansStyle(
                      colors.inkMuted,
                      size: 13,
                      height: 22,
                      weight: 600,
                    ),
                  ),
                ),
              ),
          ],
        ),
        for (final child in children) ...[
          const SizedBox(height: PulseSpacing.space3),
          child,
        ],
      ],
    );
  }
}

class _InsightCard extends StatelessWidget {
  const _InsightCard({required this.insight, this.onAction});

  final InsightView insight;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final (ink, soft) = domainColors(colors, insight.domain);
    final action = insight.action;
    return PulseCard(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 36,
            height: 36,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: soft,
              borderRadius: BorderRadius.circular(12),
            ),
            child: PulseIconView(insight.icon, size: 20, color: ink),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(insight.title, style: sansStyle(colors.ink, weight: 600)),
                Text(insight.body, style: sansStyle(colors.inkMuted)),
                if (action != null) ...[
                  const SizedBox(height: PulseSpacing.space2),
                  Semantics(
                    button: true,
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: onAction,
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            action,
                            style: sansStyle(
                              colors.ink,
                              size: 13,
                              height: 22,
                              weight: 600,
                            ),
                          ),
                          const SizedBox(width: PulseSpacing.space1),
                          PulseIconView(
                            PulseIcon.chevronRight,
                            size: 14,
                            color: colors.ink,
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Timeline extends StatelessWidget {
  const _Timeline({required this.entries, this.onActivity});

  final List<TimelineEntry> entries;
  final ValueChanged<String>? onActivity;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    if (entries.isEmpty) {
      return PulseCard(
        child: Text(
          'Nothing recorded yet today.',
          style: sansStyle(colors.inkMuted),
        ),
      );
    }
    return PulseCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, entry) in entries.indexed) ...[
            if (i > 0) const PulseDivider(),
            _TimelineRow(
              entry: entry,
              onTap: switch ((entry.activityId, onActivity)) {
                (final id?, final open?) => () => open(id),
                _ => null,
              },
            ),
          ],
        ],
      ),
    );
  }
}

class _TimelineRow extends StatelessWidget {
  const _TimelineRow({required this.entry, this.onTap});

  final TimelineEntry entry;

  /// Opens the row's workout, for an activity.
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final planned = entry.kind == TimelineKind.planned;
    final value = entry.value;
    final unit = entry.unit;
    final small = sansStyle(colors.inkMuted, size: 13, height: 18);
    return Semantics(
      container: true,
      label: [
        entry.title,
        entry.subtitle,
        if (value != null) '$value ${unit ?? ''}'.trim(),
      ].join('. '),
      excludeSemantics: true,
      button: onTap != null,
      onTap: onTap,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(
            vertical: PulseSpacing.space3,
            horizontal: PulseSpacing.space4,
          ),
          child: Row(
            children: [
              _TimelineIcon(kind: entry.kind),
              const SizedBox(width: PulseSpacing.space3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      entry.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: sansStyle(colors.ink, weight: 600),
                    ),
                    Text(
                      entry.subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: small,
                    ),
                  ],
                ),
              ),
              if (value != null) ...[
                const SizedBox(width: PulseSpacing.space3),
                Column(
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    Text(
                      value,
                      style: numStyle(
                        planned ? colors.inkMuted : colors.ink,
                        semibold: true,
                      ),
                    ),
                    if (unit != null) Text(unit, style: small),
                  ],
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _TimelineIcon extends StatelessWidget {
  const _TimelineIcon({required this.kind});

  final TimelineKind kind;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    if (kind == TimelineKind.planned) {
      return CustomPaint(
        painter: _DashedBox(colors.inkFaint),
        child: SizedBox.square(
          dimension: 40,
          child: Center(
            child: PulseIconView(
              PulseIcon.plus,
              size: 20,
              color: colors.inkMuted,
            ),
          ),
        ),
      );
    }
    final (ink, soft) = switch (kind) {
      TimelineKind.sleep => (colors.sleep, colors.sleepSoft),
      TimelineKind.meals => (colors.fuel, colors.fuelSoft),
      TimelineKind.strength => (colors.muscle, colors.muscleSoft),
      _ => (colors.strain, colors.strainSoft),
    };
    final Widget icon = switch (kind) {
      TimelineKind.sleep => PulseIconView(
        PulseIcon.sleep,
        size: 20,
        color: ink,
      ),
      TimelineKind.meals => DraftIconView(DraftIcon.bowl, size: 20, color: ink),
      TimelineKind.strength => PulseIconView(
        PulseIcon.body,
        size: 20,
        color: ink,
      ),
      _ => PulseIconView(PulseIcon.run, size: 20, color: ink),
    };
    return Container(
      width: 40,
      height: 40,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: soft,
        borderRadius: BorderRadius.circular(12),
      ),
      child: icon,
    );
  }
}

/// The planned row's 1.5-point dashed outline, 12-point corners.
class _DashedBox extends CustomPainter {
  const _DashedBox(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    const width = 1.5;
    final rrect = RRect.fromRectAndRadius(
      (Offset.zero & size).deflate(width / 2),
      const Radius.circular(12 - width / 2),
    );
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = width
      ..color = color;
    final path = Path()..addRRect(rrect);
    // Dashes as Chrome draws a dashed border: as long as it is three times as wide, the gaps as long.
    const dash = width * 3;
    for (final metric in path.computeMetrics()) {
      var d = 0.0;
      while (d < metric.length) {
        canvas.drawPath(
          metric.extractPath(d, math.min(d + dash, metric.length)),
          paint,
        );
        d += dash * 2;
      }
    }
  }

  @override
  bool shouldRepaint(_DashedBox old) => old.color != color;
}
