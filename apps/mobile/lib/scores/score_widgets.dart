/// The pieces the Recovery, Strain and Sleep detail screens share, as their cards draw them: the page with its range
/// control, the cards and their headers, the score ring, the line and bar charts, and the icon rows.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../routines/routines_data.dart' show problemMessage;
import '../theme/pulse_theme.dart';
import '../train/train_screen.dart' show numStyle, sansStyle;
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import '../widgets/pulse_tab_bar.dart';

export '../train/train_screen.dart' show numStyle, sansStyle;

/// A score detail screen: the back link (and an optional info button), the title, the range control, then [children]
/// 24 points apart, with the tab bar floating at the bottom. With no [children] it shows [error] or a spinner.
class ScorePage extends StatelessWidget {
  const ScorePage({
    super.key,
    required this.title,
    required this.tab,
    required this.firstRange,
    required this.children,
    required this.onBack,
    this.range = 0,
    this.onRange,
    this.info,
    this.loading = false,
    this.error,
    this.errorTitle,
    this.onRetry,
    this.onRefresh,
  });

  final String title;

  /// The tab the tab bar shows as current.
  final PulseTab tab;

  /// The first range's label: "Day", or "Night" for Sleep.
  final String firstRange;

  final List<Widget> children;
  final VoidCallback onBack;

  /// The selected range: 0 for the first, then Week, Month and 6M.
  final int range;

  /// Picks a range by its index; without it the control only shows [range].
  final ValueChanged<int>? onRange;

  /// What the info button at the top right does; without it there is no button.
  final VoidCallback? info;

  final bool loading;
  final Object? error;
  final String? errorTitle;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final error = this.error;
    final info = this.info;
    final content = <Widget>[
      Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 44),
            child: Row(
              children: [
                BackLink(label: 'Today', onTap: onBack),
                const Spacer(),
                if (info != null) _InfoButton(title: title, onTap: info),
              ],
            ),
          ),
          const SizedBox(height: PulseSpacing.space1),
          Semantics(
            header: true,
            child: Text(
              title,
              style: PulseTextStyle.titleL.style.copyWith(color: colors.ink),
            ),
          ),
        ],
      ),
      RangeControl(
        labels: [firstRange, 'Week', 'Month', '6M'],
        selected: range,
        onSelected: onRange,
      ),
      if (error != null && children.isEmpty) ...[
        PulseBanner.error(
          title: errorTitle ?? "Couldn't load it",
          message: problemMessage(error),
        ),
        PulseButton(
          label: 'Try again',
          kind: PulseButtonKind.secondary,
          onPressed: onRetry,
        ),
      ] else if (loading && children.isEmpty)
        Center(
          child: SizedBox.square(
            dimension: PulseSpacing.space5,
            child: CircularProgressIndicator(
              strokeWidth: 2,
              color: colors.inkMuted,
            ),
          ),
        )
      else
        ...children,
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
          for (final (i, child) in content.indexed) ...[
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
            child: Center(child: PulseTabBar(current: tab)),
          ),
        ],
      ),
    );
  }
}

/// The 44-point `surface-2` info button at the top right.
class _InfoButton extends StatelessWidget {
  const _InfoButton({required this.title, required this.onTap});

  final String title;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      label: 'How $title works',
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
          child: PulseIconView(PulseIcon.info, size: 20, color: colors.ink),
        ),
      ),
    );
  }
}

/// The Day (or Night), Week, Month and 6M control.
class RangeControl extends StatelessWidget {
  const RangeControl({
    super.key,
    required this.labels,
    this.selected = 0,
    this.onSelected,
  });

  final List<String> labels;
  final int selected;

  /// Picks a range by its index; without it only [selected] is enabled.
  final ValueChanged<int>? onSelected;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      container: true,
      label: 'Range',
      child: Container(
        padding: const EdgeInsets.all(PulseSpacing.space1),
        decoration: BoxDecoration(
          color: colors.surface2,
          borderRadius: BorderRadius.circular(PulseRadius.md),
        ),
        child: Row(
          children: [
            for (final (i, label) in labels.indexed)
              Expanded(
                child: Semantics(
                  button: true,
                  selected: i == selected,
                  enabled: i == selected || onSelected != null,
                  label: label,
                  excludeSemantics: true,
                  onTap: onSelected == null || i == selected
                      ? null
                      : () => onSelected!(i),
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: onSelected == null || i == selected
                        ? null
                        : () => onSelected!(i),
                    child: Container(
                      height: 32,
                      alignment: Alignment.center,
                      decoration: BoxDecoration(
                        color: i == selected
                            ? colors.surface3
                            : Colors.transparent,
                        borderRadius: BorderRadius.circular(10),
                      ),
                      child: Text(
                        label,
                        maxLines: 1,
                        style: sansStyle(
                          i == selected ? colors.ink : colors.inkMuted,
                          size: 13,
                          height: 18,
                          weight: i == selected ? 600 : 500,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// A card of the detail screens: [children] 12 points apart, 16 points in (20 for the hero).
class ScoreCard extends StatelessWidget {
  const ScoreCard({super.key, required this.children, this.hero = false});

  final List<Widget> children;
  final bool hero;

  @override
  Widget build(BuildContext context) => PulseCard(
    padding: EdgeInsets.all(hero ? PulseSpacing.space5 : PulseSpacing.space4),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, child) in children.indexed) ...[
          if (i > 0) const SizedBox(height: PulseSpacing.space3),
          child,
        ],
      ],
    ),
  );
}

/// A card's overline, with [trailing] (a note or a badge) at the right.
class CardHeader extends StatelessWidget {
  const CardHeader(this.title, {super.key, this.trailing});

  final String title;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Expanded(child: PulseOverline(title)),
      ?trailing,
    ],
  );
}

/// A 12-point note in `ink-muted`, as a card header's right side has.
class HeaderNote extends StatelessWidget {
  const HeaderNote(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) =>
      Text(text, style: sansStyle(context.pulseColors.inkMuted, size: 12));
}

/// The score screens' tag: 22 points high, 8-point corners, 12-point semibold text on a soft ground, with an optional
/// dot.
class TagBadge extends StatelessWidget {
  const TagBadge(
    this.label, {
    super.key,
    required this.ink,
    required this.fill,
    this.dot = false,
  });

  final String label;
  final Color ink;
  final Color fill;
  final bool dot;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final text = Text(
        label,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: sansStyle(ink, size: 12, height: 16, weight: 600),
      );
      return Container(
        height: 22,
        padding: const EdgeInsets.symmetric(horizontal: PulseSpacing.space2),
        decoration: BoxDecoration(
          color: fill,
          borderRadius: BorderRadius.circular(PulseRadius.sm),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (dot) ...[
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(color: ink, shape: BoxShape.circle),
              ),
              const SizedBox(width: PulseSpacing.space1),
            ],
            // Shrinks with an ellipsis where the room is bounded, such as the hero's column.
            if (constraints.hasBoundedWidth) Flexible(child: text) else text,
          ],
        ),
      );
    },
  );
}

/// A section title between cards: 20 points, semibold.
class SectionTitle extends StatelessWidget {
  const SectionTitle(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Semantics(
    header: true,
    child: Text(
      text,
      style: sansStyle(
        context.pulseColors.ink,
        size: 20,
        height: 26,
        weight: 600,
      ),
    ),
  );
}

/// A 13-point caption in `ink-muted` under a chart.
class ChartCaption extends StatelessWidget {
  const ChartCaption(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: sansStyle(context.pulseColors.inkMuted, size: 13, height: 18),
  );
}

/// The 140-point score ring: a 12-point `surface-2` track, the score's share of it in [color] from the top, and the
/// score with its caption inside.
class ScoreRing extends StatelessWidget {
  const ScoreRing({
    super.key,
    required this.value,
    required this.fraction,
    required this.caption,
    required this.color,
  });

  final String value;
  final double fraction;
  final String caption;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      label: '$value $caption',
      excludeSemantics: true,
      child: SizedBox.square(
        dimension: 140,
        child: CustomPaint(
          painter: _RingPainter(
            fraction: fraction,
            color: color,
            track: colors.surface2,
          ),
          child: Center(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  value,
                  style: numStyle(color, size: 44, height: 46, semibold: true),
                ),
                Text(caption, style: sansStyle(colors.inkMuted, size: 12)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _RingPainter extends CustomPainter {
  _RingPainter({
    required this.fraction,
    required this.color,
    required this.track,
  });

  final double fraction;
  final Color color;
  final Color track;

  @override
  void paint(Canvas canvas, Size size) {
    final center = size.center(Offset.zero);
    const radius = 64.0;
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 12
      ..color = track;
    canvas.drawCircle(center, radius, paint);
    final f = fraction.clamp(0.0, 1.0);
    if (f <= 0) return;
    paint
      ..color = color
      ..strokeCap = StrokeCap.round;
    canvas.drawArc(
      Rect.fromCircle(center: center, radius: radius),
      -math.pi / 2,
      f * 2 * math.pi,
      false,
      paint,
    );
  }

  @override
  bool shouldRepaint(_RingPainter old) =>
      old.fraction != fraction || old.color != color || old.track != track;
}

/// A chart's x-axis label: where it is (0 to 1 along the axis), its text, and its anchor (0 start, 0.5 middle, 1
/// end).
typedef AxisLabel = ({double at, String text, double align});

/// A y-axis tick: its value and label.
typedef AxisTick = ({double value, String label});

/// A line chart as the cards draw them on a 326-point grid: the normal range as a band, the ticks' gridlines with
/// their labels at the left, the line from x 28 to 320 with a dot on its last value, an optional dashed projection,
/// and the x labels under it.
class LineChartView {
  const LineChartView({
    required this.min,
    required this.max,
    required this.ticks,
    required this.labels,
    required this.lines,
    this.dashed = const [],
    this.dot,
    this.bandLow,
    this.bandHigh,
  });

  /// The values at the bottom and the top of the plot.
  final double min;
  final double max;
  final List<AxisTick> ticks;
  final List<AxisLabel> labels;

  /// The solid line's stretches, each a list of points with x from 0 to 1 and y a value.
  final List<List<Offset>> lines;

  /// The dashed projection, in the same coordinates.
  final List<Offset> dashed;

  /// The point that gets the dot; the end of the last line by default.
  final Offset? dot;

  final double? bandLow;
  final double? bandHigh;
}

/// A [LineChartView] at the card's 326 points wide and [height] high (the plot from 8 points down to 20 above the
/// bottom), drawn in [color] over a [band] range.
class ScoreLineChart extends StatelessWidget {
  const ScoreLineChart({
    super.key,
    required this.chart,
    required this.height,
    required this.color,
    required this.band,
    this.semanticLabel,
  });

  final LineChartView chart;
  final double height;
  final Color color;
  final Color band;
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      label: semanticLabel,
      excludeSemantics: true,
      child: SizedBox(
        height: height,
        child: CustomPaint(
          painter: _LinePainter(
            chart: chart,
            colors: colors,
            color: color,
            band: band,
            textScaler: MediaQuery.textScalerOf(context),
          ),
        ),
      ),
    );
  }
}

class _LinePainter extends CustomPainter {
  _LinePainter({
    required this.chart,
    required this.colors,
    required this.color,
    required this.band,
    required this.textScaler,
  });

  final LineChartView chart;
  final PulseColors colors;
  final Color color;
  final Color band;
  final TextScaler textScaler;

  static const _left = 28.0;
  static const _top = 8.0;

  @override
  void paint(Canvas canvas, Size size) {
    final right = size.width - 6;
    final bottom = size.height - 20;
    final span = chart.max - chart.min;
    double y(double v) =>
        span == 0 ? bottom : bottom - (v - chart.min) / span * (bottom - _top);
    Offset at(Offset p) => Offset(_left + p.dx * (right - _left), y(p.dy));
    final paint = Paint();
    final low = chart.bandLow;
    final high = chart.bandHigh;
    if (low != null && high != null) {
      paint.color = band;
      canvas.drawRRect(
        RRect.fromLTRBR(
          _left,
          y(high),
          right,
          y(low),
          const Radius.circular(4),
        ),
        paint,
      );
    }
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    paint
      ..color = colors.line
      ..strokeWidth = 1;
    for (final tick in chart.ticks) {
      final ty = y(tick.value);
      canvas.drawLine(Offset(_left, ty), Offset(size.width, ty), paint);
      paintText(canvas, tick.label, faint, Offset(0, ty + 4), 0, textScaler);
    }
    for (final label in chart.labels) {
      paintText(
        canvas,
        label.text,
        faint,
        Offset(_left + label.at * (right - _left), size.height - 4),
        label.align,
        textScaler,
      );
    }
    final dashed = chart.dashed;
    if (dashed.length > 1) {
      final path = Path()..addPolygon([for (final p in dashed) at(p)], false);
      canvas.drawPath(
        dashPath(path, 4, 4),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2
          ..color = color,
      );
    }
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.5
      ..strokeJoin = StrokeJoin.round
      ..strokeCap = StrokeCap.round
      ..color = color;
    for (final stretch in chart.lines) {
      if (stretch.length == 1) {
        canvas.drawCircle(at(stretch.first), 1.25, Paint()..color = color);
      } else if (stretch.length > 1) {
        canvas.drawPath(
          Path()..addPolygon([for (final p in stretch) at(p)], false),
          line,
        );
      }
    }
    final dot =
        chart.dot ??
        (chart.lines.isNotEmpty && chart.lines.last.isNotEmpty
            ? chart.lines.last.last
            : null);
    if (dot != null) {
      final c = at(dot);
      canvas
        ..drawCircle(c, 6, Paint()..color = colors.surface1)
        ..drawCircle(c, 4, Paint()..color = color);
    }
  }

  @override
  bool shouldRepaint(_LinePainter old) =>
      old.chart != chart ||
      old.colors != colors ||
      old.color != color ||
      old.band != band ||
      old.textScaler != textScaler;
}

/// [path] cut into [on]-point dashes [off] points apart, the pattern running on across its corners as SVG's does.
Path dashPath(Path path, double on, double off) {
  final out = Path();
  for (final metric in path.computeMetrics()) {
    var d = 0.0;
    while (d < metric.length) {
      out.addPath(
        metric.extractPath(d, math.min(d + on, metric.length)),
        Offset.zero,
      );
      d += on + off;
    }
  }
  return out;
}

/// Draws [text] with its baseline at [at].dy, [align] of its width left of [at].dx (0 start, 0.5 middle, 1 end).
void paintText(
  Canvas canvas,
  String text,
  TextStyle style,
  Offset at,
  double align,
  TextScaler textScaler,
) {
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

/// One bar of the last 7 days: its value (null for a day without one) and its weekday.
typedef DayBar = ({double? value, String label});

/// The last 7 days as bars on the card's 326 × 96 grid: 8 points apart, up from y 78 on a 0 to [max] scale, in
/// [color] at 40% and the last day in full, an optional [band] behind them across the chart, and each weekday under
/// its bar (the last in `ink`).
class WeekBars extends StatelessWidget {
  const WeekBars({
    super.key,
    required this.days,
    required this.max,
    required this.color,
    this.band,
    this.bandColor,
    this.semanticLabel,
  });

  final List<DayBar> days;
  final double max;
  final Color color;
  final (double, double)? band;
  final Color? bandColor;
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) => Semantics(
    label: semanticLabel,
    excludeSemantics: true,
    child: SizedBox(
      height: 96,
      child: CustomPaint(
        painter: _BarsPainter(
          days: days,
          max: max,
          color: color,
          band: band,
          bandColor: bandColor,
          colors: context.pulseColors,
          textScaler: MediaQuery.textScalerOf(context),
        ),
      ),
    ),
  );
}

class _BarsPainter extends CustomPainter {
  _BarsPainter({
    required this.days,
    required this.max,
    required this.color,
    required this.band,
    required this.bandColor,
    required this.colors,
    required this.textScaler,
  });

  final List<DayBar> days;
  final double max;
  final Color color;
  final (double, double)? band;
  final Color? bandColor;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _base = 78.0;
  static const _gap = 8.0;

  @override
  void paint(Canvas canvas, Size size) {
    double y(double v) => _base - (v / max).clamp(0.0, 1.0) * _base;
    final paint = Paint();
    if ((band, bandColor) case ((final low, final high), final fill?)) {
      paint.color = fill;
      canvas.drawRect(Rect.fromLTRB(0, y(high), size.width, y(low)), paint);
    }
    final n = days.length;
    if (n == 0) return;
    // A week's 7 bars are the card's; a month's or 6 months' narrow their gaps and corners to fit.
    final gap = n <= 7 ? _gap : 2.0;
    final width = (size.width - gap * (n - 1)) / n;
    final radius = Radius.circular(math.min(6, width / 2));
    for (final (i, day) in days.indexed) {
      final x = i * (width + gap);
      final last = i == n - 1;
      if (day.value case final value? when value > 0) {
        paint.color = last ? color : color.withValues(alpha: 0.4);
        canvas.drawRRect(
          RRect.fromLTRBR(x, y(value), x + width, _base, radius),
          paint,
        );
      }
      if (day.label.isEmpty) continue;
      paintText(
        canvas,
        day.label,
        sansStyle(last ? colors.ink : colors.inkFaint, size: 11, height: 11),
        Offset(x + width / 2, 94),
        0.5,
        textScaler,
      );
    }
  }

  @override
  bool shouldRepaint(_BarsPainter old) =>
      old.days != days ||
      old.max != max ||
      old.color != color ||
      old.band != band ||
      old.bandColor != bandColor ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

/// A row of an icon list: a 40-point icon tile, a title over a note, and a value over its unit at the right.
class IconRowView {
  const IconRowView({
    required this.title,
    this.note,
    this.value,
    this.unit,
    this.onTap,
  });

  final String title;
  final String? note;
  final String? value;
  final String? unit;
  final VoidCallback? onTap;
}

/// A list card of icon rows, 12 points above and below each and a hairline between them.
class IconRowList extends StatelessWidget {
  const IconRowList({super.key, required this.rows});

  /// Each row with its icon tile and the value's colour.
  final List<(IconRowView, Widget icon, Color? valueColor)> rows;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, (row, icon, valueColor)) in rows.indexed) ...[
            if (i > 0) const PulseDivider(),
            _IconRow(
              row: row,
              icon: icon,
              valueColor: valueColor ?? colors.ink,
            ),
          ],
        ],
      ),
    );
  }
}

class _IconRow extends StatelessWidget {
  const _IconRow({
    required this.row,
    required this.icon,
    required this.valueColor,
  });

  final IconRowView row;
  final Widget icon;
  final Color valueColor;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = row.note;
    final value = row.value;
    final unit = row.unit;
    Widget child = Padding(
      padding: const EdgeInsets.symmetric(
        vertical: PulseSpacing.space3,
        horizontal: PulseSpacing.space4,
      ),
      child: Row(
        children: [
          icon,
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(row.title, style: sansStyle(colors.ink, weight: 600)),
                if (note != null)
                  Text(
                    note,
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
              ],
            ),
          ),
          if (value != null || unit != null) ...[
            const SizedBox(width: PulseSpacing.space3),
            Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                if (value != null)
                  Text(value, style: numStyle(valueColor, semibold: true)),
                if (unit != null)
                  Text(
                    unit,
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
    if (row.onTap case final onTap?) {
      child = Semantics(
        button: true,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: child,
        ),
      );
    }
    return child;
  }
}

/// The 40-point icon tile with 12-point corners at the start of an icon row.
class IconTile extends StatelessWidget {
  const IconTile({super.key, required this.icon, required this.fill});

  /// The 20-point icon, in its own colour.
  final Widget icon;
  final Color fill;

  @override
  Widget build(BuildContext context) => Container(
    width: 40,
    height: 40,
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: fill,
      borderRadius: BorderRadius.circular(12),
    ),
    child: icon,
  );
}

/// A value over its label, as the cards' rows of two or three figures set them.
class StatCell extends StatelessWidget {
  const StatCell({
    super.key,
    required this.value,
    required this.label,
    this.color,
  });

  final String value;
  final String label;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          value,
          style: numStyle(
            color ?? colors.ink,
            size: 22,
            height: 26,
            semibold: true,
          ),
        ),
        Text(label, style: sansStyle(colors.inkMuted, size: 12, height: 16)),
      ],
    );
  }
}

/// [cells] in three equal columns 12 points apart.
class StatRow extends StatelessWidget {
  const StatRow({super.key, required this.cells});

  final List<Widget> cells;

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      for (var i = 0; i < 3; i++) ...[
        if (i > 0) const SizedBox(width: PulseSpacing.space3),
        Expanded(child: i < cells.length ? cells[i] : const SizedBox()),
      ],
    ],
  );
}

/// A 10-point `surface-2` track with pill ends, as the cards' bars are.
class TrackBar extends StatelessWidget {
  const TrackBar({super.key, required this.children});

  /// What sits on the track, positioned in its 10 points.
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 10,
    child: Stack(
      clipBehavior: Clip.none,
      children: [
        Positioned.fill(
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: context.pulseColors.surface2,
              borderRadius: BorderRadius.circular(PulseRadius.pill),
            ),
          ),
        ),
        ...children,
      ],
    ),
  );
}
