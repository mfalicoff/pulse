import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import '../widgets/pulse_tab_bar.dart';
import '../workouts/workout_routes.dart';
import 'score_data.dart';
import 'score_widgets.dart';

/// The Strain detail for [date] (today when null), loaded from the server.
class StrainRoute extends ConsumerWidget {
  const StrainRoute({super.key, this.date});

  final String? date;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final value = ref.watch(strainProvider(date));
    return StrainScreen(
      view: value.value,
      error: value.hasError && !value.isLoading ? value.error : null,
      onRetry: () => ref.invalidate(strainProvider(date)),
      onRefresh: () async {
        ref.invalidate(strainProvider(date));
        await ref
            .read(strainProvider(date).future)
            .then((_) {}, onError: (_) {});
      },
      onActivity: (id) => context.push(WorkoutRoutes.detail(id, date)),
      opens: (a) => switch (a.kind) {
        ActivityKind.strength ||
        ActivityKind.walk ||
        ActivityKind.swim ||
        ActivityKind.other => true,
        // Runs and rides have screens of their own, not built yet.
        _ => false,
      },
    );
  }
}

/// Strain (the strain card): the day's strain against its target, strain through the day, the activities, time in
/// heart rate zones, training load and the last 7 days. Built from [view]; with none it shows [error] or a spinner.
class StrainScreen extends StatelessWidget {
  const StrainScreen({
    super.key,
    required this.view,
    this.error,
    this.onRetry,
    this.onRefresh,
    this.onActivity,
    this.opens,
  });

  final StrainView? view;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  /// Opens an activity's workout view, by its id.
  final ValueChanged<String>? onActivity;

  /// Whether an activity's row opens its workout view; every row with an id when null.
  final bool Function(ActivityView)? opens;

  @override
  Widget build(BuildContext context) {
    final view = this.view;
    return ScorePage(
      title: 'Strain',
      tab: PulseTab.today,
      firstRange: 'Day',
      onBack: () => goBack(context, '/'),
      loading: view == null,
      error: error,
      errorTitle: "Couldn't load your strain",
      onRetry: onRetry,
      onRefresh: onRefresh,
      children: view == null ? const [] : _content(context, view),
    );
  }

  List<Widget> _content(BuildContext context, StrainView view) {
    final colors = context.pulseColors;
    final target = view.target;
    return [
      ScoreCard(
        hero: true,
        children: [
          Center(
            child: _Gauge(strain: view.strain, target: view.target),
          ),
          Text(
            view.summary,
            textAlign: TextAlign.center,
            style: sansStyle(colors.ink),
          ),
        ],
      ),
      ScoreCard(
        children: [
          CardHeader(
            'Through the day',
            trailing: view.planned
                ? const HeaderNote('dashed = with planned session')
                : null,
          ),
          ScoreLineChart(
            chart: view.throughDay,
            height: 120,
            color: colors.strain,
            band: colors.strainSoft,
            semanticLabel: 'Strain through the day',
          ),
        ],
      ),
      if (view.activities.isNotEmpty) ...[
        const SectionTitle('Activities'),
        IconRowList(
          rows: [
            for (final a in view.activities)
              (
                IconRowView(
                  title: a.title,
                  note: a.note,
                  value: a.strain,
                  unit: a.strain == null ? null : 'strain',
                  onTap: switch ((a.id, onActivity)) {
                    (final id?, final open?) when opens?.call(a) ?? true =>
                      () => open(id),
                    _ => null,
                  },
                ),
                _activityIcon(colors, a),
                null,
              ),
          ],
        ),
      ],
      if (view.zones.isNotEmpty) _Zones(minutes: view.zones),
      _Load(load: view.load),
      if (view.week.isNotEmpty)
        ScoreCard(
          children: [
            const CardHeader('Last 7 days'),
            WeekBars(
              days: view.week,
              max: 21,
              color: colors.strain,
              band: target == null ? null : (target.low, target.high),
              bandColor: colors.strainSoft,
              semanticLabel: [
                for (final d in view.week)
                  '${d.label} ${d.value == null ? 'no strain' : oneDecimal(d.value!)}',
              ].join(', '),
            ),
          ],
        ),
    ];
  }

  static Widget _activityIcon(PulseColors colors, ActivityView a) {
    final (icon, ink, fill) = switch (a.kind) {
      ActivityKind.steps => (PulseIcon.flame, colors.inkMuted, colors.surface2),
      ActivityKind.stress => (
        PulseIcon.heart,
        colors.inkMuted,
        colors.surface2,
      ),
      ActivityKind.strength => (
        PulseIcon.train,
        colors.muscle,
        colors.muscleSoft,
      ),
      ActivityKind.walk ||
      ActivityKind.run => (PulseIcon.run, colors.strain, colors.strainSoft),
      _ => (PulseIcon.flame, colors.strain, colors.strainSoft),
    };
    return IconTile(
      fill: fill,
      icon: PulseIconView(icon, size: 20, color: ink),
    );
  }
}

/// The 200-point strain gauge: three quarters of a circle from the bottom left, the target as a thin arc inside, the
/// strain in `strain`, and the number in the middle.
class _Gauge extends StatelessWidget {
  const _Gauge({required this.strain, required this.target});

  final double strain;
  final StrainTarget? target;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final target = this.target;
    final faint = sansStyle(colors.inkFaint, size: 11);
    return Semantics(
      label:
          'Strain ${oneDecimal(strain)}${target == null ? '' : ', target ${strainRange(target)}'}',
      excludeSemantics: true,
      child: SizedBox.square(
        dimension: 200,
        child: Stack(
          children: [
            Positioned.fill(
              child: CustomPaint(
                painter: _GaugePainter(
                  strain: strain,
                  target: target,
                  colors: colors,
                ),
              ),
            ),
            Center(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const PulseOverline('Strain'),
                  Text(
                    oneDecimal(strain),
                    style: numStyle(
                      colors.strain,
                      size: 48,
                      height: 52,
                      semibold: true,
                    ),
                  ),
                  if (target != null)
                    Text(
                      'Target ${strainRange(target)}',
                      style: sansStyle(colors.inkMuted, size: 13),
                    ),
                ],
              ),
            ),
            Positioned(left: 34, bottom: 6, child: Text('0', style: faint)),
            Positioned(right: 30, bottom: 6, child: Text('21', style: faint)),
          ],
        ),
      ),
    );
  }
}

class _GaugePainter extends CustomPainter {
  _GaugePainter({
    required this.strain,
    required this.target,
    required this.colors,
  });

  final double strain;
  final StrainTarget? target;
  final PulseColors colors;

  static const _start = 3 * math.pi / 4;
  static const _sweep = 3 * math.pi / 2;

  @override
  void paint(Canvas canvas, Size size) {
    final center = size.center(Offset.zero);
    final outer = Rect.fromCircle(center: center, radius: 93);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = 14
      ..color = colors.surface2;
    canvas.drawArc(outer, _start, _sweep, false, paint);
    if (target case final target?) {
      final from = (target.low / 21).clamp(0.0, 1.0);
      final to = (target.high / 21).clamp(0.0, 1.0);
      final inner = Paint()
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = 4
        ..color = colors.strain.withValues(alpha: 0.4);
      // The card's dash pattern starts with an empty dash, which its round caps draw as a dot at the gauge's start.
      canvas
        ..drawCircle(
          center + Offset(math.cos(_start), math.sin(_start)) * 78,
          2,
          Paint()..color = inner.color,
        )
        ..drawArc(
          Rect.fromCircle(center: center, radius: 78),
          _start + from * _sweep,
          (to - from) * _sweep,
          false,
          inner,
        );
    }
    final share = (strain / 21).clamp(0.0, 1.0);
    if (share > 0) {
      paint.color = colors.strain;
      canvas.drawArc(outer, _start, share * _sweep, false, paint);
    }
  }

  @override
  bool shouldRepaint(_GaugePainter old) =>
      old.strain != strain || old.target != target || old.colors != colors;
}

/// Time in each heart rate zone: a row per zone, the longest at 80% of the track.
class _Zones extends StatelessWidget {
  const _Zones({required this.minutes});

  final List<int> minutes;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final fills = [
      colors.inkFaint,
      colors.stateHigh,
      colors.fuel,
      colors.strain,
      colors.stateLow,
    ];
    final most = minutes.reduce(math.max);
    return ScoreCard(
      children: [
        const CardHeader('Heart-rate zones today'),
        for (final (i, m) in minutes.indexed)
          Semantics(
            label: 'Zone ${i + 1}, $m minutes',
            excludeSemantics: true,
            child: Row(
              children: [
                SizedBox(
                  width: 28,
                  child: Text(
                    'Z${i + 1}',
                    style: sansStyle(colors.inkMuted, size: 12, weight: 600),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TrackBar(
                    children: [
                      if (most > 0 && m > 0)
                        FractionallySizedBox(
                          widthFactor: (m / most * 80).round() / 100,
                          heightFactor: 1,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              color: fills[i % fills.length],
                              borderRadius: BorderRadius.circular(
                                PulseRadius.pill,
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
                const SizedBox(width: 10),
                SizedBox(
                  width: 52,
                  child: Text(
                    '$m min',
                    textAlign: TextAlign.right,
                    maxLines: 1,
                    style: numStyle(colors.ink, size: 13, semibold: true),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}

/// Training load: fitness, fatigue and form, and the acute:chronic ratio against its safe range.
class _Load extends StatelessWidget {
  const _Load({required this.load});

  final LoadView load;

  static const _safeLow = 0.8;
  static const _safeHigh = 1.3;
  static const _scale = 2.0;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final state = load.state;
    final ratio = load.ratio;
    final faint = sansStyle(colors.inkFaint, size: 11);
    return ScoreCard(
      children: [
        CardHeader(
          'Training load',
          trailing: state == null
              ? null
              : TagBadge(
                  state,
                  ink: colors.recovery,
                  fill: colors.recoverySoft,
                ),
        ),
        StatRow(
          cells: [
            StatCell(value: load.fitness, label: 'Fitness (42 d)'),
            StatCell(value: load.fatigue, label: 'Fatigue (7 d)'),
            StatCell(
              value: load.form,
              label: 'Form',
              color: load.formPositive ? colors.recovery : colors.stateMid,
            ),
          ],
        ),
        if (ratio != null)
          Semantics(
            label: 'Load ratio ${ratio.toStringAsFixed(2)}, safe 0.8 to 1.3',
            excludeSemantics: true,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Load ratio ${ratio.toStringAsFixed(2)}',
                        style: sansStyle(colors.ink, size: 13, weight: 600),
                      ),
                    ),
                    Text(
                      'safe 0.8–1.3',
                      style: sansStyle(colors.inkMuted, size: 13),
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                LayoutBuilder(
                  builder: (context, constraints) {
                    final w = constraints.maxWidth;
                    final safe = ratio >= _safeLow && ratio <= _safeHigh;
                    return TrackBar(
                      children: [
                        Positioned(
                          left: _safeLow / _scale * w,
                          width: (_safeHigh - _safeLow) / _scale * w,
                          top: 0,
                          bottom: 0,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              color: colors.recoverySoft,
                              borderRadius: BorderRadius.circular(
                                PulseRadius.pill,
                              ),
                            ),
                          ),
                        ),
                        Positioned(
                          left: (ratio / _scale).clamp(0.0, 1.0) * w - 7,
                          // 14 points inside a 2-point border, as the card's box is.
                          top: -2,
                          width: 18,
                          height: 18,
                          child: Container(
                            decoration: BoxDecoration(
                              color: safe ? colors.recovery : colors.stateMid,
                              shape: BoxShape.circle,
                              border: Border.all(
                                color: colors.surface1,
                                width: 2,
                              ),
                            ),
                          ),
                        ),
                      ],
                    );
                  },
                ),
                const SizedBox(height: PulseSpacing.space1),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    Text('0', style: faint),
                    Text('1.0', style: faint),
                    Text('2.0', style: faint),
                  ],
                ),
              ],
            ),
          ),
        Row(
          children: [
            Text(
              'Fitness trend',
              style: sansStyle(colors.ink, size: 13, weight: 600),
            ),
            const SizedBox(width: PulseSpacing.space1),
            CustomPaint(
              size: const Size.square(14),
              painter: _ChevronPainter(colors.ink),
            ),
          ],
        ),
      ],
    );
  }
}

/// The link's 14-point chevron, at the card's 2-point stroke.
class _ChevronPainter extends CustomPainter {
  _ChevronPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final s = size.width / 24;
    canvas.drawPath(
      Path()
        ..moveTo(9.5 * s, 6 * s)
        ..lineTo(15.5 * s, 12 * s)
        ..lineTo(9.5 * s, 18 * s),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2 * s
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..color = color,
    );
  }

  @override
  bool shouldRepaint(_ChevronPainter old) => old.color != color;
}
