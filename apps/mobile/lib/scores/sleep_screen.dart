import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';
import '../widgets/draft_icons.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import '../widgets/pulse_tab_bar.dart';
import 'score_data.dart';
import 'score_widgets.dart';

/// The Sleep detail for the night ending on [date] (today when null), loaded from the server, over the night or the
/// range picked.
class SleepRoute extends ConsumerStatefulWidget {
  const SleepRoute({super.key, this.date});

  final String? date;

  @override
  ConsumerState<SleepRoute> createState() => _SleepRouteState();
}

class _SleepRouteState extends ConsumerState<SleepRoute> {
  /// The range picked: 0 for the day, then Week, Month and 6M ([scoreRanges]).
  var _range = 0;

  @override
  Widget build(BuildContext context) {
    final date = widget.date;
    final range = scoreRanges[_range];
    final provider = range == null
        ? sleepProvider(date)
        : sleepRangeProvider((date: date, range: range));
    final value = ref.watch(provider);
    return SleepScreen(
      view: value.value,
      error: value.hasError && !value.isLoading ? value.error : null,
      range: _range,
      onRange: (i) => setState(() => _range = i),
      onRetry: () => ref.invalidate(provider),
      onRefresh: () async {
        ref.invalidate(provider);
        await ref.read(provider.future).then((_) {}, onError: (_) {});
      },
    );
  }
}

/// The colour of a sleep stage: `deep`, `sleep` for REM, `sleep-light`, and `ink-faint` awake.
Color stageColor(PulseColors colors, StageKind stage) => switch (stage) {
  StageKind.deep => colors.deep,
  StageKind.rem => colors.sleep,
  StageKind.light => colors.sleepLight,
  StageKind.awake => colors.inkFaint,
};

/// Sleep (the sleep card, and the Sleep tab): last night's score, its stages, tonight's need with a bedtime, bed and
/// wake times over the week, and the overnight figures. Built from [view]; with none it shows [error] or a spinner.
class SleepScreen extends StatelessWidget {
  const SleepScreen({
    super.key,
    required this.view,
    this.error,
    this.range = 0,
    this.onRange,
    this.onRetry,
    this.onRefresh,
  });

  final SleepView? view;

  /// The range shown, and how to pick another ([ScorePage]).
  final int range;
  final ValueChanged<int>? onRange;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  @override
  Widget build(BuildContext context) {
    final view = this.view;
    return ScorePage(
      title: 'Sleep',
      tab: PulseTab.sleep,
      firstRange: 'Night',
      range: range,
      onRange: onRange,
      onBack: () => goBack(context, '/'),
      loading: view == null,
      error: error,
      errorTitle: "Couldn't load your sleep",
      onRetry: onRetry,
      onRefresh: onRefresh,
      children: view == null ? const [] : _content(context, view),
    );
  }

  List<Widget> _content(BuildContext context, SleepView view) {
    final colors = context.pulseColors;
    final drift = view.drift;
    return [
      _Hero(view: view),
      if (view.totals.isNotEmpty)
        ScoreCard(
          children: [
            CardHeader(view.stagesTitle),
            if (view.stages.isNotEmpty)
              _Hypnogram(spans: view.stages, labels: view.stageLabels),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                for (var i = 0; i < 4; i++) ...[
                  if (i > 0) const SizedBox(width: PulseSpacing.space2),
                  Expanded(
                    child: i < view.totals.length
                        ? _StageTotal(total: view.totals[i])
                        : const SizedBox(),
                  ),
                ],
              ],
            ),
          ],
        ),
      if (view.tonight != null) _Need(view: view),
      if (view.consistency.nights.isNotEmpty)
        ScoreCard(
          children: [
            CardHeader(
              'Consistency',
              trailing: drift == null
                  ? null
                  : TagBadge(drift, ink: colors.sleep, fill: colors.sleepSoft),
            ),
            _Consistency(view: view.consistency),
            if (view.consistencyCaption case final caption?)
              ChartCaption(caption),
          ],
        ),
      if (view.overnight.isNotEmpty)
        ScoreCard(
          children: [
            const CardHeader('Overnight'),
            StatRow(
              cells: [
                for (final s in view.overnight)
                  StatCell(value: s.value, label: s.label),
              ],
            ),
            if (view.overnightCaption case final caption?)
              ChartCaption(caption),
          ],
        ),
    ];
  }
}

class _Hero extends StatelessWidget {
  const _Hero({required this.view});

  final SleepView view;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final score = view.score;
    final asleep = view.asleep;
    final missing = view.missing;
    return ScoreCard(
      hero: true,
      children: [
        Row(
          children: [
            ScoreRing(
              value: score?.toString() ?? '—',
              fraction: (score ?? 0) / 100,
              caption: 'sleep score',
              color: colors.sleep,
            ),
            const SizedBox(width: PulseSpacing.space5),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (asleep != null)
                    Text.rich(
                      TextSpan(
                        children: [
                          TextSpan(
                            text: asleep,
                            style: numStyle(
                              colors.ink,
                              size: 28,
                              height: 32,
                              semibold: true,
                            ),
                          ),
                          TextSpan(text: ' ', style: sansStyle(colors.ink)),
                          TextSpan(
                            text: 'asleep',
                            style: sansStyle(colors.inkMuted, size: 13),
                          ),
                        ],
                      ),
                    ),
                  if (asleep != null && view.lines.isNotEmpty)
                    const SizedBox(height: PulseSpacing.space2),
                  Text(
                    view.lines.join('\n'),
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
                ],
              ),
            ),
          ],
        ),
        if (missing != null) ChartCaption(missing),
      ],
    );
  }
}

class _StageTotal extends StatelessWidget {
  const _StageTotal({required this.total});

  final StageTotal total;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = total.note;
    return Semantics(
      label: '${total.label} ${total.duration}${note == null ? '' : ', $note'}',
      excludeSemantics: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  color: stageColor(colors, total.stage),
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
              const SizedBox(width: 6),
              Text(total.label, style: sansStyle(colors.inkMuted, size: 12)),
            ],
          ),
          Text(
            total.duration,
            style: numStyle(colors.ink, size: 17, semibold: true),
          ),
          if (note != null)
            Text(note, style: sansStyle(colors.inkFaint, size: 11)),
        ],
      ),
    );
  }
}

/// The hypnogram on the card's 326 × 122 grid: a row per stage from x 48, the stretches 18 points high, and the
/// times under it.
class _Hypnogram extends StatelessWidget {
  const _Hypnogram({required this.spans, required this.labels});

  final List<StageSpan> spans;
  final List<AxisLabel> labels;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
    child: SizedBox(
      height: 122,
      child: CustomPaint(
        painter: _HypnogramPainter(
          spans: spans,
          labels: labels,
          colors: context.pulseColors,
          textScaler: MediaQuery.textScalerOf(context),
        ),
      ),
    ),
  );
}

class _HypnogramPainter extends CustomPainter {
  _HypnogramPainter({
    required this.spans,
    required this.labels,
    required this.colors,
    required this.textScaler,
  });

  final List<StageSpan> spans;
  final List<AxisLabel> labels;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _left = 48.0;
  static const _names = ['Awake', 'REM', 'Light', 'Deep'];

  @override
  void paint(Canvas canvas, Size size) {
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    for (final (i, name) in _names.indexed) {
      paintText(canvas, name, faint, Offset(0, 19 + 24.0 * i), 0, textScaler);
    }
    final width = size.width - _left;
    final paint = Paint();
    for (final s in spans) {
      final x0 = _left + s.start * width;
      final x1 = _left + s.end * width;
      final top = 6 + 24.0 * s.stage.index;
      paint.color = stageColor(colors, s.stage);
      final w = x1 - x0;
      canvas.drawRRect(
        RRect.fromLTRBXY(x0, top, x1, top + 18, w / 2 < 4 ? w / 2 : 4, 4),
        paint,
      );
    }
    for (final label in labels) {
      paintText(
        canvas,
        label.text,
        faint,
        Offset(_left + label.at * width, 118),
        label.align,
        textScaler,
      );
    }
  }

  @override
  bool shouldRepaint(_HypnogramPainter old) =>
      old.spans != spans ||
      old.labels != labels ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

class _Need extends StatelessWidget {
  const _Need({required this.view});

  final SleepView view;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final bedBy = view.bedBy;
    final wake = view.wake;
    final body = sansStyle(colors.ink, size: 14, height: 20);
    return ScoreCard(
      children: [
        CardHeader(
          'Tonight you need',
          trailing: Text(
            view.tonight ?? '',
            style: numStyle(colors.sleep, size: 17, semibold: true),
          ),
        ),
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (i, row) in view.needRows.indexed) ...[
              if (i > 0) const PulseDivider(),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 10),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            row.title,
                            style: sansStyle(colors.ink, size: 14, weight: 600),
                          ),
                          if (row.note case final note?)
                            Text(
                              note,
                              style: sansStyle(colors.inkMuted, size: 12),
                            ),
                        ],
                      ),
                    ),
                    Text(
                      row.value,
                      style: numStyle(colors.ink, semibold: true),
                    ),
                  ],
                ),
              ),
            ],
          ],
        ),
        if (bedBy != null && wake != null)
          Container(
            padding: const EdgeInsets.all(PulseSpacing.space3),
            decoration: BoxDecoration(
              color: colors.sleepSoft,
              borderRadius: BorderRadius.circular(PulseRadius.md),
            ),
            child: Row(
              children: [
                // The card's flex row shrinks its 20-point icon to 14 beside the long line.
                DraftIconView(DraftIcon.clock, size: 14, color: colors.sleep),
                const SizedBox(width: 10),
                Expanded(
                  child: Text.rich(
                    TextSpan(
                      style: body,
                      children: [
                        const TextSpan(text: 'Be in bed by '),
                        TextSpan(
                          text: bedBy,
                          style: body.copyWith(
                            fontWeight: FontWeight.w700,
                            fontVariations: const [FontVariation('wght', 700)],
                          ),
                        ),
                        TextSpan(text: ' to wake at $wake with your need met.'),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}

/// Bed and wake times on the card's 326 × 164 grid: a row per night 20 points apart, each a 12-point bar from bed to
/// wake on an hour scale from x 36, tonight's bedtime as a column behind them, and the hours under it.
class _Consistency extends StatelessWidget {
  const _Consistency({required this.view});

  final ConsistencyView view;

  @override
  Widget build(BuildContext context) => Semantics(
    label: [
      for (final n in view.nights)
        if (n.bed != null && n.wake != null)
          '${n.label} ${_clock(n.bed!)} to ${_clock(n.wake!)}',
    ].join(', '),
    excludeSemantics: true,
    child: SizedBox(
      height: 164,
      child: CustomPaint(
        painter: _ConsistencyPainter(
          view: view,
          colors: context.pulseColors,
          textScaler: MediaQuery.textScalerOf(context),
        ),
      ),
    ),
  );

  static String _clock(double hours) {
    final minutes = ((hours % 24) * 60).round() % (24 * 60);
    return clockTime(minutes ~/ 60, minutes % 60);
  }
}

class _ConsistencyPainter extends CustomPainter {
  _ConsistencyPainter({
    required this.view,
    required this.colors,
    required this.textScaler,
  });

  final ConsistencyView view;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _left = 36.0;

  @override
  void paint(Canvas canvas, Size size) {
    final span = view.end - view.start;
    double x(double h) =>
        _left + (h - view.start) / span * (size.width - _left);
    final paint = Paint();
    final rows = view.nights.length;
    // The card's week is a row every 20 points; a month's or 6 months' rows share the same 140.
    final pitch = rows <= 7 ? 20.0 : 140.0 / rows;
    final radius = Radius.circular(math.min(6, pitch * 0.3));
    if (view.bedBy case final bed?) {
      paint.color = colors.sleepSoft;
      canvas.drawRect(
        Rect.fromLTRB(x(bed), 0, x(bed + 0.5), pitch * rows + 2),
        paint,
      );
    }
    for (final (i, night) in view.nights.indexed) {
      final last = i == rows - 1;
      if (night.label.isNotEmpty) {
        paintText(
          canvas,
          night.label,
          sansStyle(last ? colors.ink : colors.inkFaint, size: 11, height: 11),
          Offset(0, pitch * (i + 0.7)),
          0,
          textScaler,
        );
      }
      if ((night.bed, night.wake) case (final bed?, final wake?)) {
        paint.color = last
            ? colors.sleep
            : colors.sleep.withValues(alpha: 0.45);
        canvas.drawRRect(
          RRect.fromLTRBR(
            x(bed),
            pitch * (i + 0.2),
            x(wake),
            pitch * (i + 0.8),
            radius,
          ),
          paint,
        );
      }
    }
    for (final (hour, text) in view.labels) {
      paintText(
        canvas,
        text,
        sansStyle(colors.inkFaint, size: 11, height: 11),
        Offset(x(hour), size.height - 4),
        0.5,
        textScaler,
      );
    }
  }

  @override
  bool shouldRepaint(_ConsistencyPainter old) =>
      old.view != view || old.colors != colors || old.textScaler != textScaler;
}
