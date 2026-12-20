import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../routines/muscles.dart';
import '../routines/routes.dart';
import '../routines/routines_data.dart';
import '../routines/routines_screen.dart' show RoutineIcon;
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_tab_bar.dart';
import 'body_map.dart';
import 'train_data.dart';
import 'train_routes.dart';

/// The colour of a readiness band: `state-high` ready, `state-mid` trainable or recovering, `state-low` rest.
Color bandColor(PulseColors colors, MuscleBand band) => switch (band) {
  MuscleBand.ready => colors.stateHigh,
  MuscleBand.trainable || MuscleBand.recovering => colors.stateMid,
  MuscleBand.rest => colors.stateLow,
};

/// Numerals as the cards set them (`.num`): Space Grotesk with tabular figures.
TextStyle numStyle(
  Color color, {
  double size = 15,
  double height = 22,
  bool semibold = false,
}) => TextStyle(
  fontFamily: PulseFonts.display,
  fontFamilyFallback: PulseFonts.displayFallback,
  fontSize: size,
  height: height / size,
  fontWeight: semibold ? FontWeight.w600 : FontWeight.w500,
  fontVariations: [FontVariation('wght', semibold ? 600 : 500)],
  fontFeatures: const [FontFeature.tabularFigures()],
  leadingDistribution: TextLeadingDistribution.even,
  color: color,
);

/// Inter at [size] on a [height]-point line, in [color].
TextStyle sansStyle(
  Color color, {
  double size = 15,
  double height = 22,
  int weight = 400,
}) => PulseTextStyle.body.style.copyWith(
  fontSize: size,
  height: height / size,
  fontWeight: FontWeight.values[weight ~/ 100 - 1],
  fontVariations: [FontVariation('wght', weight.toDouble())],
  color: color,
);

/// The Train tab, loading today's readiness and the routines from the server.
class TrainRoute extends ConsumerWidget {
  const TrainRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final value = ref.watch(trainProvider);
    return TrainScreen(
      view: value.value,
      error: value.hasError && !value.isLoading ? value.error : null,
      onRetry: () => ref.invalidate(trainProvider),
      onRefresh: () async {
        ref
          ..invalidate(routineListProvider)
          ..invalidate(trainProvider);
        await ref.read(trainProvider.future).catchError((_) => _empty);
      },
    );
  }

  static const _empty = TrainView(muscles: []);
}

/// Train (the train card): the muscle map, the routine due next, every muscle's readiness, the week's hard sets and
/// the routines. Built from [view]; with none it shows [error] or a spinner.
class TrainScreen extends StatelessWidget {
  const TrainScreen({
    super.key,
    required this.view,
    this.error,
    this.onRetry,
    this.onRefresh,
  });

  final TrainView? view;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final view = this.view;
    final error = this.error;
    final children = <Widget>[
      Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PulseOverline('Muscle readiness'),
          const SizedBox(height: PulseSpacing.space1),
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Expanded(
                child: Semantics(
                  header: true,
                  child: Text(
                    'Train',
                    style: PulseTextStyle.titleL.style.copyWith(
                      color: colors.ink,
                    ),
                  ),
                ),
              ),
              // Offline, when the cached readiness shown is from, as Today says it beside its sync button.
              if (view?.offlineLabel case final label?)
                Text(label, style: sansStyle(colors.inkMuted, size: 13)),
            ],
          ),
        ],
      ),
      if (view != null) ..._content(context, view),
      if (view == null && error != null) ...[
        PulseBanner.error(
          title: "Couldn't load your muscle readiness",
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
            child: const Center(child: PulseTabBar(current: PulseTab.train)),
          ),
        ],
      ),
    );
  }

  List<Widget> _content(BuildContext context, TrainView view) {
    final colors = context.pulseColors;
    final listed = view.listed;
    final next = view.next;
    final weekly = view.weekly;
    return [
      _MapCard(muscles: view.muscles),
      if (next != null)
        _NextCard(
          next: next,
          onLog: () => GoRouter.maybeOf(context)?.push(TrainRoutes.log()),
        ),
      if (listed.isNotEmpty) ...[
        Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Semantics(
                header: true,
                child: Text(
                  'All muscles',
                  style: sansStyle(
                    colors.ink,
                    size: 20,
                    height: 26,
                    weight: 600,
                  ),
                ),
              ),
            ),
            Text(
              'lowest first',
              style: sansStyle(colors.inkMuted, size: 13, height: 18),
            ),
          ],
        ),
        _MuscleList(muscles: listed),
      ],
      if (weekly != null) _WeeklyCard(weekly: weekly),
      _RoutinesRow(
        count: view.routineCount,
        onTap: () => GoRouter.maybeOf(context)?.push(RoutineRoutes.list),
      ),
    ];
  }
}

class _MapCard extends StatelessWidget {
  const _MapCard({required this.muscles});

  final List<MuscleReading> muscles;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final byMuscle = {for (final m in muscles) m.muscle: m};
    Color? colorOf(Muscle muscle) => switch (byMuscle[muscle]) {
      final m? => bandColor(colors, m.band),
      null => null,
    };
    final resting = {
      for (final m in muscles)
        if (m.band == MuscleBand.rest) m.muscle,
    };
    final caption = sansStyle(colors.inkMuted, size: 12);
    Widget figure(BodySide side) {
      final shown = musclesOn(side);
      final rest = [
        for (final m in muscles)
          if (m.band == MuscleBand.rest && shown.contains(m.muscle))
            muscleName(m.muscle).toLowerCase(),
      ];
      return Semantics(
        label: rest.isEmpty
            ? '${side.label}: nothing needs rest'
            : '${side.label}: ${joinAnd(rest)} need rest',
        excludeSemantics: true,
        child: Column(
          children: [
            BodyFigure(side: side, colorOf: colorOf, resting: resting),
            // The figure sits on a text line as an inline image does, 6 points above the caption.
            const SizedBox(height: 6),
            Text(side.label, style: caption),
          ],
        ),
      );
    }

    Widget legend(Color color, String label) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 10,
          height: 10,
          decoration: BoxDecoration(
            color: color,
            borderRadius: BorderRadius.circular(3),
          ),
        ),
        const SizedBox(width: 6),
        Text(label, style: caption),
      ],
    );

    return PulseCard(
      padding: const EdgeInsets.all(PulseSpacing.space5),
      child: Column(
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceAround,
            children: [figure(BodySide.front), figure(BodySide.back)],
          ),
          const SizedBox(height: PulseSpacing.space3),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: PulseSpacing.space3,
            runSpacing: PulseSpacing.space3,
            children: [
              legend(colors.stateHigh, 'Ready 80+'),
              legend(colors.stateMid, 'Recovering'),
              legend(colors.stateLow, 'Rest <40'),
              legend(colors.line, 'Not trained'),
            ],
          ),
        ],
      ),
    );
  }
}

class _NextCard extends StatelessWidget {
  const _NextCard({required this.next, required this.onLog});

  final NextRoutineView next;
  final VoidCallback onLog;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final strain = next.strain;
    final note = next.note;
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const Expanded(child: PulseOverline('Next in your program')),
              if (strain != null)
                Container(
                  height: 22,
                  padding: const EdgeInsets.symmetric(
                    horizontal: PulseSpacing.space2,
                  ),
                  alignment: Alignment.center,
                  decoration: BoxDecoration(
                    color: colors.strainSoft,
                    borderRadius: BorderRadius.circular(PulseRadius.sm),
                  ),
                  child: Text(
                    'Est. strain $strain',
                    style: sansStyle(
                      colors.strain,
                      size: 12,
                      height: 16,
                      weight: 600,
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: PulseSpacing.space3),
          Text(
            next.name,
            style: sansStyle(colors.ink, size: 20, height: 26, weight: 600),
          ),
          const SizedBox(height: PulseSpacing.space1),
          Text(
            'Routine from your MacroFactor Workouts program',
            style: sansStyle(colors.inkFaint, size: 13),
          ),
          if (note != null) ...[
            const SizedBox(height: PulseSpacing.space3),
            Text(note, style: sansStyle(colors.inkMuted, size: 14, height: 20)),
          ],
          if (next.exercises.isNotEmpty) ...[
            const SizedBox(height: PulseSpacing.space3),
            for (final (i, (name, detail)) in next.exercises.indexed) ...[
              if (i > 0) const SizedBox(height: PulseSpacing.space2),
              Row(
                children: [
                  Expanded(
                    child: Text(name, style: sansStyle(colors.ink, size: 14)),
                  ),
                  Text(detail, style: numStyle(colors.inkMuted, size: 14)),
                ],
              ),
            ],
          ],
          const SizedBox(height: PulseSpacing.space3),
          PulseButton(
            label: 'Log as done',
            icon: PulseIcon.check,
            onPressed: onLog,
          ),
        ],
      ),
    );
  }
}

class _MuscleList extends StatelessWidget {
  const _MuscleList({required this.muscles});

  final List<MuscleReading> muscles;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, m) in muscles.indexed) ...[
            if (i > 0) const PulseDivider(),
            Semantics(
              label:
                  '${muscleName(m.muscle)}, readiness ${m.readiness}. ${m.line}',
              excludeSemantics: true,
              child: Padding(
                // The card's screen is a little taller than its artboard, which clips the list's foot: the last
                // row keeps 3 of its 10 points under it.
                padding: EdgeInsets.fromLTRB(
                  PulseSpacing.space4,
                  10,
                  PulseSpacing.space4,
                  i == muscles.length - 1 ? 3 : 10,
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            muscleName(m.muscle),
                            style: sansStyle(
                              colors.ink,
                              size: 14,
                              height: 20,
                              weight: 600,
                            ),
                          ),
                          Text(
                            m.line!,
                            style: sansStyle(
                              colors.inkMuted,
                              size: 12,
                              height: 16,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: PulseSpacing.space3),
                    SizedBox(
                      width: 96,
                      height: 8,
                      child: _Bar(
                        value: m.readiness / 100,
                        color: bandColor(colors, m.band),
                      ),
                    ),
                    const SizedBox(width: PulseSpacing.space3),
                    SizedBox(
                      width: 44,
                      child: Text(
                        '${m.readiness}',
                        textAlign: TextAlign.right,
                        style: numStyle(
                          bandColor(colors, m.band),
                          semibold: true,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// A pill track in `surface-2` filled to [value] in [color].
class _Bar extends StatelessWidget {
  const _Bar({required this.value, required this.color});

  final double value;
  final Color color;

  @override
  Widget build(BuildContext context) => ClipRRect(
    borderRadius: BorderRadius.circular(PulseRadius.pill),
    child: ColoredBox(
      color: context.pulseColors.surface2,
      child: Align(
        alignment: Alignment.centerLeft,
        child: FractionallySizedBox(
          widthFactor: value.clamp(0, 1),
          heightFactor: 1,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: color,
              borderRadius: BorderRadius.circular(PulseRadius.pill),
            ),
          ),
        ),
      ),
    ),
  );
}

class _WeeklyCard extends StatelessWidget {
  const _WeeklyCard({required this.weekly});

  final WeeklySetsView weekly;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = weekly.note;
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const PulseOverline('Hard sets this week'),
          const SizedBox(height: PulseSpacing.space3),
          Semantics(
            label: [
              for (final (label, sets) in weekly.groups)
                '$label ${formatSets(sets)}',
            ].join(', '),
            excludeSemantics: true,
            child: SizedBox(
              height: 132,
              child: CustomPaint(
                painter: _WeeklyPainter(
                  weekly: weekly,
                  colors: colors,
                  textScaler: MediaQuery.textScalerOf(context),
                ),
              ),
            ),
          ),
          if (note != null) ...[
            const SizedBox(height: PulseSpacing.space3),
            Text(note, style: sansStyle(colors.inkMuted, size: 13, height: 18)),
          ],
        ],
      ),
    );
  }
}

/// The hard sets chart on its 326 × 132 grid: the growth range as a `muscle-soft` band, one 32-point bar per group,
/// in `muscle` from the range's bottom up and in `state-mid` under it, with its sets above and its label below.
class _WeeklyPainter extends CustomPainter {
  _WeeklyPainter({
    required this.weekly,
    required this.colors,
    required this.textScaler,
  });

  final WeeklySetsView weekly;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _base = 110.0;
  static const _barWidth = 32.0;

  @override
  void paint(Canvas canvas, Size size) {
    final groups = weekly.groups;
    final top = [
      weekly.high * 1.2,
      for (final (_, sets) in groups) sets * 1.1,
    ].reduce(math.max);
    double y(double sets) => _base - sets / top * _base;
    final paint = Paint();
    paint.color = colors.muscleSoft;
    canvas.drawRect(
      Rect.fromLTRB(0, y(weekly.high), size.width, y(weekly.low)),
      paint,
    );
    final range =
        'growth range ${formatSets(weekly.low)}–${formatSets(weekly.high)}';
    _text(
      canvas,
      range,
      sansStyle(colors.inkMuted, size: 11, height: 11),
      Offset(size.width, y(weekly.high) - 4),
      align: 1,
    );
    final step = groups.length < 2
        ? 0.0
        : (size.width - _barWidth) / (groups.length - 1);
    for (final (i, (label, sets)) in groups.indexed) {
      final x = i * step;
      paint.color = sets >= weekly.low ? colors.muscle : colors.stateMid;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTRB(x, y(sets), x + _barWidth, _base),
          const Radius.circular(6),
        ),
        paint,
      );
      _text(
        canvas,
        formatSets(sets),
        numStyle(colors.ink, size: 11, height: 11, semibold: true),
        Offset(x + _barWidth / 2, y(sets) - 5),
        align: 0.5,
      );
      _text(
        canvas,
        label,
        sansStyle(colors.inkFaint, size: 11, height: 11),
        Offset(x + _barWidth / 2, 126),
        align: 0.5,
      );
    }
  }

  /// Draws [text] with its baseline at [at].dy, [align] of its width left of [at].dx (0 start, 0.5 middle, 1 end).
  void _text(
    Canvas canvas,
    String text,
    TextStyle style,
    Offset at, {
    required double align,
  }) {
    final painter = TextPainter(
      text: TextSpan(text: text, style: style),
      textDirection: TextDirection.ltr,
      textScaler: textScaler,
    )..layout();
    final baseline = painter.computeDistanceToActualBaseline(
      TextBaseline.alphabetic,
    );
    painter
      ..paint(canvas, Offset(at.dx - painter.width * align, at.dy - baseline))
      ..dispose();
  }

  @override
  bool shouldRepaint(_WeeklyPainter old) =>
      old.weekly != weekly ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

class _RoutinesRow extends StatelessWidget {
  const _RoutinesRow({required this.count, required this.onTap});

  final int count;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      label: 'Routines, $count. Your MacroFactor program',
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: PulseCard(
          padding: const EdgeInsets.symmetric(
            horizontal: PulseSpacing.space4,
            vertical: 14,
          ),
          child: Row(
            children: [
              const RoutineIcon(),
              const SizedBox(width: PulseSpacing.space3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Routines', style: sansStyle(colors.ink, weight: 600)),
                    Text(
                      'Your MacroFactor program',
                      style: sansStyle(colors.inkMuted, size: 13, height: 18),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: PulseSpacing.space3),
              Text('$count', style: numStyle(colors.inkMuted)),
              const SizedBox(width: PulseSpacing.space3),
              PulseIconView(
                PulseIcon.chevronRight,
                size: 20,
                color: colors.inkMuted,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
