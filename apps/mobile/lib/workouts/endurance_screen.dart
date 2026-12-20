part of 'workout_screen.dart';

/// A run or a ride (the run-detail and ride-detail cards), built from [view]: its title, sources and time, the route
/// or the power, its figures, then each section it has.
class EnduranceScreen extends StatelessWidget {
  const EnduranceScreen({
    super.key,
    required this.view,
    this.onRefresh,
    this.onBack,
    this.onZones,
    this.mapBackdrop,
    this.initialMode,
  });

  final EnduranceView view;
  final Future<void> Function()? onRefresh;
  final VoidCallback? onBack;

  /// Opens the training zones: the zones' links and the threshold suggestion.
  final VoidCallback? onZones;

  /// What the route is drawn over: map tiles. Without it, a plain `surface-2` ground.
  final Widget? mapBackdrop;

  /// What the route is coloured by at first: heart rate when the route has it.
  final RouteMode? initialMode;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final view = this.view;
    final content = <Widget>[
      _Header(
        title: view.title,
        sources: view.sources,
        meta: view.meta,
        onBack: onBack ?? () => goBack(context, ScoreRoutes.strain),
      ),
      if (view.map case final map?)
        _EnduranceMap(
          map: map,
          backdrop: mapBackdrop,
          initialMode: initialMode,
        ),
      if (view.power case final power?) _PowerCard(power: power),
      if (view.tiles.isNotEmpty) _TileGrid(tiles: view.tiles),
      if (view.charts.isNotEmpty) _SeriesCard(charts: view.charts),
      if (view.zones.isNotEmpty)
        _ChartsCard(blocks: view.zones, onZones: onZones),
      if (view.intervals case final intervals?)
        _IntervalsCard(intervals: intervals),
      if (view.splits case final splits?) _RunSplitsCard(splits: splits),
      if (view.powerCurve case final curve?)
        _PowerCurveCard(
          curve: curve,
          hint: view.thresholdHint,
          onZones: onZones,
        ),
      if (view.recovery case final recovery?) _RecoveryCard(recovery: recovery),
      if (view.performance.isNotEmpty)
        _Card(
          children: [
            const _HeaderRow(title: 'Performance'),
            ..._figureRows(view.performance),
          ],
        ),
      if (view.dynamics.isNotEmpty)
        _Card(
          children: [
            _HeaderRow(
              title: 'Running dynamics',
              trailing: view.dynamicsNote == null
                  ? null
                  : Text(
                      view.dynamicsNote!,
                      style: sansStyle(colors.inkFaint, size: 12),
                    ),
            ),
            _TileGrid(tiles: view.dynamics),
          ],
        ),
      if (view.effect case final effect?) _EffectCard(effect: effect),
    ];
    Widget scroll = SingleChildScrollView(
      physics: const AlwaysScrollableScrollPhysics(),
      padding: EdgeInsets.fromLTRB(
        PulseSpacing.space4,
        math.max(48, padding.top + PulseSpacing.space2),
        PulseSpacing.space4,
        PulseSpacing.space8 + padding.bottom,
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
    return Scaffold(body: scroll);
  }
}

// --- The map -----------------------------------------------------------------------------------------------------

/// The route on a 358 × 244 map in a card, coloured by heart rate, pace or elevation, with the kilometres marked, and
/// the colours' legend under it.
class _EnduranceMap extends StatefulWidget {
  const _EnduranceMap({
    required this.map,
    required this.backdrop,
    required this.initialMode,
  });

  final EnduranceMapView map;
  final Widget? backdrop;
  final RouteMode? initialMode;

  @override
  State<_EnduranceMap> createState() => _EnduranceMapState();
}

/// The elevation colours: the low end and the high end of a grey ramp the map draws in either theme.
const _lowGround = (90, 90, 100);
const _highGround = (240, 240, 250);

Color _groundShade(double shade) {
  final t = shade.clamp(0.0, 1.0);
  int mix(int a, int b) => (a + (b - a) * t).round();
  return Color.fromARGB(
    255,
    mix(_lowGround.$1, _highGround.$1),
    mix(_lowGround.$2, _highGround.$2),
    mix(_lowGround.$3, _highGround.$3),
  );
}

class _EnduranceMapState extends State<_EnduranceMap> {
  late RouteMode? _mode = _initial();

  RouteMode? _initial() {
    final modes = widget.map.modes;
    final initial = widget.initialMode;
    if (initial != null && modes.contains(initial)) return initial;
    return modes.firstOrNull;
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final map = widget.map;
    final mode = _mode;
    final modes = map.modes;
    final light = Theme.of(context).brightness == Brightness.light;
    final radius = BorderRadius.circular(PulseRadius.lg);
    final chrome = colors.bg.withValues(alpha: 0.85);
    final segments = switch (mode) {
      RouteMode.heartRate => [
        for (final z in map.heartRateZones!) zoneColor(colors, z),
      ],
      RouteMode.pace => [for (final z in map.paceZones!) zoneColor(colors, z)],
      RouteMode.elevation => [for (final s in map.shades!) _groundShade(s)],
      null => null,
    };
    final legend = switch (mode) {
      RouteMode.heartRate || RouteMode.pace => [
        for (var n = 1; n <= 5; n++)
          (
            n == 1 ? (mode == RouteMode.pace ? 'Pace Z1' : 'HR Z1') : 'Z$n',
            zoneColor(colors, n),
          ),
      ],
      RouteMode.elevation => [
        if (map.lowLabel case final low?) (low, _groundShade(0)),
        if (map.highLabel case final high?) (high, _groundShade(1)),
      ],
      null => const <(String, Color)>[],
    };
    return Container(
      decoration: BoxDecoration(
        color: colors.surface1,
        borderRadius: radius,
        border: light ? Border.all(color: colors.line) : null,
      ),
      child: ClipRRect(
        borderRadius: radius,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AspectRatio(
              aspectRatio: 358 / 244,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  widget.backdrop ?? ColoredBox(color: colors.surface2),
                  Semantics(
                    image: true,
                    label: 'Route map',
                    excludeSemantics: true,
                    child: CustomPaint(
                      painter: _EnduranceRoutePainter(
                        points: map.points,
                        segments:
                            segments ??
                            [
                              for (var i = 1; i < map.points.length; i++)
                                colors.ink,
                            ],
                        markers: map.markers,
                        colors: colors,
                        textScaler: MediaQuery.textScalerOf(context),
                      ),
                    ),
                  ),
                  if (modes.length > 1)
                    Positioned(
                      top: 10,
                      left: 10,
                      child: Semantics(
                        container: true,
                        label: 'Colour route by',
                        child: Container(
                          padding: const EdgeInsets.all(3),
                          decoration: BoxDecoration(
                            color: chrome,
                            borderRadius: BorderRadius.circular(12),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              for (final (i, m) in modes.indexed) ...[
                                if (i > 0) const SizedBox(width: 2),
                                _ModeButton(
                                  label: switch (m) {
                                    RouteMode.heartRate => 'Heart rate',
                                    RouteMode.pace => 'Pace',
                                    RouteMode.elevation => 'Elevation',
                                  },
                                  selected: m == mode,
                                  onTap: () => setState(() => _mode = m),
                                ),
                              ],
                            ],
                          ),
                        ),
                      ),
                    ),
                  Positioned(
                    top: 10,
                    right: 10,
                    child: ExcludeSemantics(
                      child: Container(
                        width: 36,
                        height: 36,
                        alignment: Alignment.center,
                        decoration: BoxDecoration(
                          color: chrome,
                          borderRadius: BorderRadius.circular(10),
                        ),
                        child: DraftIconView(
                          DraftIcon.link,
                          size: 18,
                          color: colors.ink,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
            if (legend.isNotEmpty)
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 10, 12, 12),
                child: ExcludeSemantics(
                  child: Wrap(
                    spacing: 10,
                    children: [
                      for (final (label, color) in legend)
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Container(
                              width: 12,
                              height: 4,
                              decoration: BoxDecoration(
                                color: color,
                                borderRadius: BorderRadius.circular(2),
                              ),
                            ),
                            const SizedBox(width: 5),
                            Text(
                              label,
                              style: sansStyle(colors.inkMuted, size: 11),
                            ),
                          ],
                        ),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _ModeButton extends StatelessWidget {
  const _ModeButton({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          height: 32,
          padding: const EdgeInsets.symmetric(horizontal: 12),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: selected ? colors.ink : null,
            borderRadius: BorderRadius.circular(9),
          ),
          child: Text(
            label,
            style: sansStyle(
              selected ? colors.onAccent : colors.inkMuted,
              size: 12,
              height: 15,
              weight: 600,
            ),
          ),
        ),
      ),
    );
  }
}

class _EnduranceRoutePainter extends CustomPainter {
  _EnduranceRoutePainter({
    required this.points,
    required this.segments,
    required this.markers,
    required this.colors,
    required this.textScaler,
  });

  final List<Offset> points;
  final List<Color> segments;
  final List<Offset> markers;
  final PulseColors colors;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.isEmpty) return;
    Offset at(Offset p) => Offset(p.dx * size.width, p.dy * size.height);
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 5
      ..strokeCap = StrokeCap.round;
    for (var i = 1; i < points.length; i++) {
      line.color = i - 1 < segments.length ? segments[i - 1] : colors.ink;
      canvas.drawLine(at(points[i - 1]), at(points[i]), line);
    }
    final ring = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5
      ..color = colors.ink;
    final style = sansStyle(colors.ink, size: 9, height: 11, weight: 700);
    for (final (i, m) in markers.indexed) {
      final c = at(m);
      canvas
        ..drawCircle(c, 8, Paint()..color = colors.bg)
        ..drawCircle(c, 8, ring);
      paintText(
        canvas,
        '${i + 1}',
        style,
        Offset(c.dx, c.dy + 3.5),
        0.5,
        textScaler,
      );
    }
    final start = at(points.first);
    canvas
      ..drawCircle(start, 7, Paint()..color = colors.recovery)
      ..drawCircle(
        start,
        7,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5
          ..color = colors.bg,
      );
  }

  @override
  bool shouldRepaint(_EnduranceRoutePainter old) =>
      old.points != points ||
      old.segments != segments ||
      old.markers != markers ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

// --- Figures -------------------------------------------------------------------------------------------------------

/// Tiles in three columns 8 points apart, each row as tall as its tallest tile.
class _TileGrid extends StatelessWidget {
  const _TileGrid({required this.tiles});

  final List<EnduranceTile> tiles;

  @override
  Widget build(BuildContext context) {
    final rows = <List<EnduranceTile>>[
      for (var i = 0; i < tiles.length; i += 3)
        tiles.sublist(i, math.min(i + 3, tiles.length)),
    ];
    return Column(
      children: [
        for (final (r, row) in rows.indexed) ...[
          if (r > 0) const SizedBox(height: PulseSpacing.space2),
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (var i = 0; i < 3; i++) ...[
                  if (i > 0) const SizedBox(width: PulseSpacing.space2),
                  Expanded(
                    child: i < row.length
                        ? _EnduranceTileView(tile: row[i])
                        : const SizedBox(),
                  ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }
}

class _EnduranceTileView extends StatelessWidget {
  const _EnduranceTileView({required this.tile});

  final EnduranceTile tile;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final zone = tile.zone;
    return Semantics(
      label: '${tile.value} ${tile.label}',
      excludeSemantics: true,
      child: PulseCard(
        radius: PulseRadius.md,
        padding: const EdgeInsets.all(PulseSpacing.space3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              tile.value,
              maxLines: 1,
              style: numStyle(
                tile.strain
                    ? colors.strain
                    : zone != null
                    ? zoneColor(colors, zone)
                    : colors.ink,
                size: 20,
                height: 24,
                semibold: true,
              ),
            ),
            Text(tile.label, style: sansStyle(colors.inkMuted, size: 12)),
          ],
        ),
      ),
    );
  }
}

Color? _figureColor(PulseColors colors, FigureTone? tone) => switch (tone) {
  FigureTone.strain => colors.strain,
  FigureTone.good => colors.stateHigh,
  FigureTone.mid => colors.stateMid,
  FigureTone.low => colors.stateLow,
  null => null,
};

/// Rows of figures, a hairline above each but the first.
List<Widget> _figureRows(List<FigureRow> rows) => [
  for (final (i, row) in rows.indexed) _FigureRowView(row: row, first: i == 0),
];

class _FigureRowView extends StatelessWidget {
  const _FigureRowView({required this.row, required this.first});

  final FigureRow row;
  final bool first;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = row.note;
    return Semantics(
      label: '${row.title}: ${row.value}${note == null ? '' : ', $note'}',
      excludeSemantics: true,
      child: Container(
        padding: const EdgeInsets.symmetric(vertical: 9),
        decoration: first
            ? null
            : BoxDecoration(
                border: Border(top: BorderSide(color: colors.line)),
              ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Flexible(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    row.title,
                    style: sansStyle(colors.ink, size: 14, weight: 600),
                  ),
                  if (note != null)
                    Text(note, style: sansStyle(colors.inkFaint, size: 12)),
                ],
              ),
            ),
            const SizedBox(width: PulseSpacing.space3),
            Text(
              row.value,
              textAlign: TextAlign.right,
              style: numStyle(
                _figureColor(colors, row.tone) ?? colors.ink,
                semibold: true,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

// --- Charts --------------------------------------------------------------------------------------------------------

/// The charts over the workout's time, a hairline between each.
class _SeriesCard extends StatelessWidget {
  const _SeriesCard({required this.charts});

  final List<SeriesChartView> charts;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return _Card(
      children: [
        for (final (i, chart) in charts.indexed) ...[
          if (i > 0) const _Hairline(),
          _HeaderRow(
            title: chart.title,
            trailing: chart.note == null
                ? null
                : Text(chart.note!, style: numStyle(colors.inkMuted, size: 13)),
          ),
          Semantics(
            label: '${chart.title} chart, 0:00 to ${chart.end}',
            excludeSemantics: true,
            child: SizedBox(
              height: chart.height,
              child: CustomPaint(
                painter: _SeriesPainter(
                  chart: chart,
                  colors: colors,
                  textScaler: MediaQuery.textScalerOf(context),
                ),
              ),
            ),
          ),
        ],
      ],
    );
  }
}

/// The plots' common frame: the line from x 30 to 322 of the card's 326 points, gridlines to its right edge, and
/// the plot from 6 points down to 18 above the bottom, where the time labels sit.
const _plotLeft = 30.0;
const _plotWidth = 292.0;
const _plotTop = 6.0;

class _SeriesPainter extends CustomPainter {
  _SeriesPainter({
    required this.chart,
    required this.colors,
    required this.textScaler,
  });

  final SeriesChartView chart;
  final PulseColors colors;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    final bottom = size.height - 18;
    double y(double v) => bottom - v * (bottom - _plotTop);
    Offset at(Offset p) => Offset(_plotLeft + p.dx * _plotWidth, y(p.dy));
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    for (final band in chart.bands) {
      canvas.drawRect(
        Rect.fromLTRB(
          _plotLeft,
          y(band.high),
          _plotLeft + _plotWidth,
          y(band.low),
        ),
        Paint()..color = zoneColor(colors, band.zone).withValues(alpha: 0.1),
      );
    }
    final grid = Paint()
      ..color = colors.line
      ..strokeWidth = 1;
    for (final tick in chart.ticks) {
      final ty = y(tick.at);
      canvas.drawLine(Offset(_plotLeft, ty), Offset(size.width, ty), grid);
      paintText(canvas, tick.label, faint, Offset(0, ty + 4), 0, textScaler);
    }
    _timeLabels(
      canvas,
      faint,
      size.height - 3,
      chart.middle,
      chart.end,
      _plotLeft + _plotWidth,
      textScaler,
    );
    final color = switch (chart.style) {
      SeriesStyle.heartRate => colors.inkFaint,
      SeriesStyle.pace => colors.sleep,
      SeriesStyle.elevation => colors.inkMuted,
      SeriesStyle.cadence => colors.fat,
    };
    if (chart.style == SeriesStyle.elevation) {
      for (final stretch in chart.line) {
        if (stretch.length < 2) continue;
        final area = Path()..moveTo(at(stretch.first).dx, bottom);
        for (final p in stretch) {
          final q = at(p);
          area.lineTo(q.dx, q.dy);
        }
        area
          ..lineTo(at(stretch.last).dx, bottom)
          ..close();
        canvas.drawPath(area, Paint()..color = color.withValues(alpha: 0.35));
      }
    }
    if (chart.style == SeriesStyle.heartRate) {
      final segment = Paint()
        ..strokeWidth = 2.5
        ..strokeCap = StrokeCap.round;
      for (final (s, stretch) in chart.line.indexed) {
        final zones = chart.zones != null && s < chart.zones!.length
            ? chart.zones![s]
            : const <int>[];
        for (var i = 1; i < stretch.length; i++) {
          segment.color = i - 1 < zones.length
              ? zoneColor(colors, zones[i - 1])
              : color;
          canvas.drawLine(at(stretch[i - 1]), at(stretch[i]), segment);
        }
      }
      return;
    }
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeJoin = StrokeJoin.round
      ..color = color;
    for (final stretch in chart.line) {
      if (stretch.length == 1) {
        canvas.drawCircle(at(stretch.first), 1, Paint()..color = color);
      } else if (stretch.length > 1) {
        canvas.drawPath(
          Path()..addPolygon([for (final p in stretch) at(p)], false),
          line,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_SeriesPainter old) =>
      old.chart != chart ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

/// "0:00" at the plot's left, [middle] at the card's middle and [end] ending at [right], on the [baseline].
void _timeLabels(
  Canvas canvas,
  TextStyle style,
  double baseline,
  String middle,
  String end,
  double right,
  TextScaler textScaler,
) {
  paintText(canvas, '0:00', style, Offset(_plotLeft, baseline), 0, textScaler);
  paintText(
    canvas,
    middle,
    style,
    Offset(_plotLeft + _plotWidth / 2, baseline),
    0.5,
    textScaler,
  );
  paintText(canvas, end, style, Offset(right, baseline), 1, textScaler);
}

/// [points] as a dashed line, [on] points drawn and [off] skipped.
void _dashed(
  Canvas canvas,
  List<Offset> points,
  Paint paint,
  double on,
  double off,
) {
  if (points.length < 2) return;
  final path = Path()..addPolygon(points, false);
  for (final metric in path.computeMetrics()) {
    for (var d = 0.0; d < metric.length; d += on + off) {
      canvas.drawPath(
        metric.extractPath(d, math.min(d + on, metric.length)),
        paint,
      );
    }
  }
}

/// The ride's power and heart rate: its device, then the bars under their overline.
class _PowerCard extends StatelessWidget {
  const _PowerCard({required this.power});

  final PowerChartView power;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final badge = power.badge;
    final device = power.device;
    return _Card(
      children: [
        if (badge != null || device != null)
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              if (badge != null)
                _SmallBadge(badge, ink: colors.inkMuted, fill: colors.surface2),
              if (device != null)
                Flexible(
                  child: Text(
                    device,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: sansStyle(colors.inkMuted, size: 12),
                  ),
                ),
            ],
          ),
        _HeaderRow(
          title: 'Power and heart rate',
          trailing: power.heartRate.isEmpty
              ? null
              : Text(
                  'white line = HR',
                  style: sansStyle(colors.inkMuted, size: 12),
                ),
        ),
        Semantics(
          label: 'Power and heart rate chart, 0:00 to ${power.end}',
          excludeSemantics: true,
          child: SizedBox(
            height: 150,
            child: CustomPaint(
              painter: _PowerPainter(
                power: power,
                colors: colors,
                textScaler: MediaQuery.textScalerOf(context),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

class _PowerPainter extends CustomPainter {
  _PowerPainter({
    required this.power,
    required this.colors,
    required this.textScaler,
  });

  final PowerChartView power;
  final PulseColors colors;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    final bottom = size.height - 18;
    double y(double v) => bottom - v * (bottom - _plotTop);
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    for (final tick in power.ticks) {
      paintText(
        canvas,
        tick.label,
        faint,
        Offset(0, y(tick.at) + 4),
        0,
        textScaler,
      );
    }
    final n = power.bars.length;
    final step = n == 0 ? 0.0 : _plotWidth / n;
    final bar = Paint();
    for (var i = 0; i < n; i++) {
      bar.color = zoneColor(
        colors,
        i < power.zones.length ? power.zones[i] : 1,
      );
      canvas.drawRect(
        Rect.fromLTWH(
          _plotLeft + i * step,
          y(power.bars[i]),
          step * 1.16,
          power.bars[i] * (bottom - _plotTop),
        ),
        bar,
      );
    }
    if (power.ftp case final ftp?) {
      final fy = y(ftp);
      _dashed(
        canvas,
        [Offset(_plotLeft, fy), Offset(size.width, fy)],
        Paint()
          ..strokeWidth = 1
          ..color = colors.ink.withValues(alpha: 0.6),
        4,
        4,
      );
      if (power.ftpLabel case final label?) {
        paintText(
          canvas,
          label,
          sansStyle(colors.inkMuted, size: 10, height: 10),
          Offset(size.width - 2, fy - 4),
          1,
          textScaler,
        );
      }
    }
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.8
      ..color = colors.ink;
    for (final stretch in power.heartRate) {
      if (stretch.length < 2) continue;
      canvas.drawPath(
        Path()..addPolygon([
          for (final p in stretch)
            Offset(_plotLeft + p.dx * _plotWidth, y(p.dy)),
        ], false),
        line,
      );
    }
    _timeLabels(
      canvas,
      faint,
      size.height - 3,
      power.middle,
      power.end,
      _plotLeft + math.max(0, n - 1) * step,
      textScaler,
    );
  }

  @override
  bool shouldRepaint(_PowerPainter old) =>
      old.power != power ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

/// A 22-point badge with 8-point corners: "Indoor · no GPS", "+7 vs usual".
class _SmallBadge extends StatelessWidget {
  const _SmallBadge(this.label, {required this.ink, required this.fill});

  final String label;
  final Color ink;
  final Color fill;

  @override
  Widget build(BuildContext context) => Container(
    height: 22,
    padding: const EdgeInsets.symmetric(horizontal: 8),
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: fill,
      borderRadius: BorderRadius.circular(8),
    ),
    child: Text(
      label,
      maxLines: 1,
      style: sansStyle(ink, size: 12, height: 16, weight: 600),
    ),
  );
}

// --- Tables --------------------------------------------------------------------------------------------------------

/// A table row: [cells] in columns of [widths] (null for the one that takes the rest), 8 points apart.
Widget _tableRow(List<double?> widths, List<Widget> cells) => Row(
  children: [
    for (final (i, w) in widths.indexed) ...[
      if (i > 0) const SizedBox(width: PulseSpacing.space2),
      if (w == null)
        Expanded(child: cells[i])
      else
        SizedBox(width: w, child: cells[i]),
    ],
  ],
);

/// A table: its headings 6 points over the first row, each row [padding] points in above and below a hairline.
class _Table extends StatelessWidget {
  const _Table({
    required this.widths,
    required this.headings,
    required this.rows,
    required this.padding,
  });

  final List<double?> widths;
  final List<String> headings;
  final List<(String, List<Widget>)> rows;
  final double padding;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final heading = _headingStyle(colors);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ExcludeSemantics(
          child: Padding(
            padding: const EdgeInsets.only(bottom: 6),
            child: _tableRow(widths, [
              for (final (i, h) in headings.indexed)
                Text(
                  h,
                  textAlign: i < 2 ? TextAlign.left : TextAlign.right,
                  style: heading,
                ),
            ]),
          ),
        ),
        for (final (label, cells) in rows)
          Semantics(
            label: label,
            excludeSemantics: true,
            child: Container(
              padding: EdgeInsets.symmetric(vertical: padding),
              decoration: BoxDecoration(
                border: Border(top: BorderSide(color: colors.line)),
              ),
              child: _tableRow(widths, cells),
            ),
          ),
      ],
    );
  }
}

/// A pace or power bar [share] of the cell wide (at least [min]), then [value] 8 points after it.
class _BarValue extends StatelessWidget {
  const _BarValue({
    required this.share,
    required this.color,
    required this.value,
    this.min = 0,
  });

  final double share;
  final Color color;
  final String value;
  final double min;

  /// The value may run past the cell, as the card's does when the bar is long: the columns at its right are
  /// right-aligned, so it doesn't meet them.
  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final width = math.max(min, constraints.maxWidth * share.clamp(0.0, 1.0));
      return SizedBox(
        height: 22,
        child: Stack(
          clipBehavior: Clip.none,
          children: [
            Positioned(
              left: 0,
              top: 7,
              width: width,
              height: 8,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: color,
                  borderRadius: BorderRadius.circular(PulseRadius.pill),
                ),
              ),
            ),
            Positioned(
              left: width + PulseSpacing.space2,
              top: 0,
              child: Text(
                value,
                maxLines: 1,
                softWrap: false,
                style: numStyle(
                  context.pulseColors.ink,
                  size: 13,
                  semibold: true,
                ),
              ),
            ),
          ],
        ),
      );
    },
  );
}

/// A run's splits: each one's pace as a bar, its heart rate in its zone's colour, its climb and cadence.
class _RunSplitsCard extends StatelessWidget {
  const _RunSplitsCard({required this.splits});

  final RunSplitsView splits;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final muted = numStyle(colors.inkMuted, size: 13);
    final note = splits.note;
    return _Card(
      children: [
        _HeaderRow(
          title: 'Splits',
          trailing: note == null
              ? null
              : Text(note, style: sansStyle(colors.inkMuted, size: 12)),
        ),
        _Table(
          widths: const [22, null, 44, 40, 34],
          headings: [splits.unit, 'PACE', 'HR', 'ELEV', 'SPM'],
          padding: 7,
          rows: [
            for (final s in splits.rows)
              (
                '${splits.unit} ${s.label}: pace ${s.pace}, heart rate ${s.heartRate}, '
                    'elevation ${s.elevation}, cadence ${s.cadence}',
                [
                  Text(s.label, maxLines: 1, softWrap: false, style: muted),
                  _BarValue(share: s.share, color: colors.sleep, value: s.pace),
                  Text(
                    s.heartRate,
                    textAlign: TextAlign.right,
                    style: numStyle(
                      s.zone == null ? colors.ink : zoneColor(colors, s.zone!),
                      size: 13,
                      semibold: true,
                    ),
                  ),
                  Text(s.elevation, textAlign: TextAlign.right, style: muted),
                  Text(s.cadence, textAlign: TextAlign.right, style: muted),
                ],
              ),
          ],
        ),
      ],
    );
  }
}

/// A structured ride's work intervals.
class _IntervalsCard extends StatelessWidget {
  const _IntervalsCard({required this.intervals});

  final IntervalsView intervals;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final muted = numStyle(colors.inkMuted, size: 13);
    final summary = intervals.summary;
    final note = intervals.note;
    return _Card(
      children: [
        _HeaderRow(
          title: 'Intervals',
          trailing: summary == null
              ? null
              : Text(summary, style: sansStyle(colors.inkMuted, size: 12)),
        ),
        _Table(
          widths: const [18, null, 40, 62, 28],
          headings: const ['#', 'AVG POWER', 'FTP', 'HR', 'RPM'],
          padding: 8,
          rows: [
            for (final r in intervals.rows)
              (
                'Interval ${r.number}: ${r.power}, ${r.ftp} of FTP, heart rate ${r.heartRate} '
                    'to ${r.maxHeartRate}, cadence ${r.cadence}',
                [
                  Text('${r.number}', style: muted),
                  _BarValue(
                    share: r.share,
                    color: zoneColor(colors, r.zone),
                    value: r.power,
                    min: 12,
                  ),
                  Text(r.ftp, textAlign: TextAlign.right, style: muted),
                  Text.rich(
                    TextSpan(
                      children: [
                        TextSpan(text: '${r.heartRate} '),
                        TextSpan(
                          text: '/ ${r.maxHeartRate}',
                          style: TextStyle(color: colors.inkFaint),
                        ),
                      ],
                    ),
                    textAlign: TextAlign.right,
                    maxLines: 1,
                    softWrap: false,
                    style: numStyle(colors.ink, size: 13),
                  ),
                  Text(r.cadence, textAlign: TextAlign.right, style: muted),
                ],
              ),
          ],
        ),
        if (note != null) _Note(note),
      ],
    );
  }
}

// --- Power curve and recovery --------------------------------------------------------------------------------------

/// The ride's best power at each duration against the 90-day best, and a suggestion to review the FTP.
class _PowerCurveCard extends StatelessWidget {
  const _PowerCurveCard({
    required this.curve,
    required this.hint,
    required this.onZones,
  });

  final PowerCurveView curve;
  final ThresholdHintView? hint;
  final VoidCallback? onZones;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = curve.note;
    final hint = this.hint;
    return _Card(
      children: [
        _HeaderRow(
          title: 'Power curve',
          trailing: note == null
              ? null
              : Text(note, style: sansStyle(colors.inkMuted, size: 12)),
        ),
        Semantics(
          label: 'Power curve chart',
          excludeSemantics: true,
          child: SizedBox(
            height: 130,
            child: CustomPaint(
              painter: _PowerCurvePainter(
                curve: curve,
                colors: colors,
                textScaler: MediaQuery.textScalerOf(context),
              ),
            ),
          ),
        ),
        if (hint != null)
          Semantics(
            button: onZones != null,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: onZones,
              child: Container(
                padding: const EdgeInsets.all(PulseSpacing.space3),
                decoration: BoxDecoration(
                  color: colors.recoverySoft,
                  borderRadius: BorderRadius.circular(PulseRadius.md),
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    DraftIconView(
                      DraftIcon.zones,
                      size: 20,
                      color: colors.recovery,
                    ),
                    const SizedBox(width: PulseSpacing.space3),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            hint.title,
                            style: sansStyle(colors.ink, weight: 600),
                          ),
                          Text(
                            hint.message,
                            style: sansStyle(
                              colors.inkMuted,
                              size: 13,
                              height: 18,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
      ],
    );
  }
}

class _PowerCurvePainter extends CustomPainter {
  _PowerCurvePainter({
    required this.curve,
    required this.colors,
    required this.textScaler,
  });

  final PowerCurveView curve;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _first = 42.0;
  static const _last = 308.0;

  @override
  void paint(Canvas canvas, Size size) {
    final bottom = size.height - 18;
    double y(double v) => bottom - v * (bottom - _plotTop);
    final n = curve.labels.length;
    double x(int i) => n < 2 ? _first : _first + i * (_last - _first) / (n - 1);
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    final grid = Paint()
      ..color = colors.line
      ..strokeWidth = 1;
    for (final tick in curve.ticks) {
      final ty = y(tick.at);
      paintText(canvas, tick.label, faint, Offset(0, ty + 4), 0, textScaler);
      canvas.drawLine(Offset(34, ty), Offset(size.width, ty), grid);
    }
    for (final (i, label) in curve.labels.indexed) {
      paintText(
        canvas,
        label,
        faint,
        Offset(x(i), size.height - 3),
        0.5,
        textScaler,
      );
    }
    List<Offset> points(List<double?> values) => [
      for (final (i, v) in values.indexed)
        if (v != null) Offset(x(i), y(v)),
    ];
    if (curve.best case final best?) {
      _dashed(
        canvas,
        points(best),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2
          ..color = colors.inkFaint,
        4,
        4,
      );
    }
    final ride = points(curve.ride);
    if (ride.length > 1) {
      canvas.drawPath(
        Path()..addPolygon(ride, false),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5
          ..color = colors.strain,
      );
    }
    final mark = curve.mark;
    if (mark != null && mark < curve.ride.length) {
      if (curve.ride[mark] case final v?) {
        final c = Offset(x(mark), y(v));
        _dot(canvas, c, 5, colors.strain, colors.surface1);
        if (curve.markLabel case final label?) {
          paintText(
            canvas,
            label,
            numStyle(colors.ink, size: 12, height: 12, semibold: true),
            Offset(c.dx + 8, c.dy - 8),
            0,
            textScaler,
          );
        }
      }
    }
  }

  @override
  bool shouldRepaint(_PowerCurvePainter old) =>
      old.curve != curve ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

/// A dot of [radius] in [fill], ringed 2 points wide in [ring].
void _dot(Canvas canvas, Offset c, double radius, Color fill, Color ring) =>
    canvas
      ..drawCircle(c, radius, Paint()..color = fill)
      ..drawCircle(
        c,
        radius,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2
          ..color = ring,
      );

/// Heart rate at the stop and how far it fell, against the usual drop.
class _RecoveryCard extends StatelessWidget {
  const _RecoveryCard({required this.recovery});

  final RecoveryView recovery;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final badge = recovery.badge;
    final trend = recovery.trend;
    final scaler = MediaQuery.textScalerOf(context);
    final message = Text(
      recovery.message,
      style: sansStyle(colors.inkMuted, size: 13, height: 18),
    );
    return _Card(
      children: [
        _HeaderRow(
          title: 'Recovery heart rate',
          trailing: badge == null
              ? null
              : _SmallBadge(
                  badge,
                  ink: _toneColor(colors, recovery.badgeTone),
                  fill: recovery.badgeTone == Tone.high
                      ? colors.recoverySoft
                      : colors.surface2,
                ),
        ),
        Semantics(
          label: 'Recovery heart rate chart: ${recovery.labels.join(', ')}',
          excludeSemantics: true,
          child: SizedBox(
            height: 120,
            child: CustomPaint(
              painter: _RecoveryPainter(
                recovery: recovery,
                colors: colors,
                textScaler: scaler,
              ),
            ),
          ),
        ),
        if (trend == null)
          message
        else
          Row(
            children: [
              Expanded(child: message),
              const SizedBox(width: PulseSpacing.space3),
              ExcludeSemantics(
                child: SizedBox(
                  width: 120,
                  height: 44,
                  child: CustomPaint(
                    painter: _TrendPainter(points: trend, colors: colors),
                  ),
                ),
              ),
            ],
          ),
        Text(
          'From watch heart rate for 2 minutes after you stop. Keep the watch on, standing or walking.',
          style: sansStyle(colors.inkFaint, size: 12),
        ),
      ],
    );
  }
}

class _RecoveryPainter extends CustomPainter {
  _RecoveryPainter({
    required this.recovery,
    required this.colors,
    required this.textScaler,
  });

  final RecoveryView recovery;
  final PulseColors colors;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    const bottom = 102.0;
    Offset at(Offset p) => Offset(
      _plotLeft + p.dx * _plotWidth,
      bottom - p.dy * (bottom - _plotTop),
    );
    final guide = Paint()
      ..strokeWidth = 1
      ..color = colors.line;
    final curve = recovery.curve;
    final marked = curve.isEmpty
        ? const <int>[]
        : [0, curve.length ~/ 2, curve.length - 1];
    final label = numStyle(colors.ink, size: 12, height: 12, semibold: true);
    for (final (k, i) in marked.indexed) {
      final c = at(curve[i]);
      _dashed(canvas, [Offset(c.dx, 6), Offset(c.dx, bottom)], guide, 3, 3);
      _dot(canvas, c, 4.5, colors.recovery, colors.surface1);
      if (k < recovery.labels.length) {
        paintText(
          canvas,
          recovery.labels[k],
          label,
          Offset(k == 2 ? c.dx - 30 : c.dx + 6, c.dy - 8),
          0,
          textScaler,
        );
      }
    }
    if (curve.length > 1) {
      canvas.drawPath(
        Path()..addPolygon([for (final p in curve) at(p)], false),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5
          ..color = colors.recovery,
      );
    }
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    const baseline = 117.0;
    paintText(
      canvas,
      'Stop',
      faint,
      const Offset(_plotLeft, baseline),
      0,
      textScaler,
    );
    paintText(
      canvas,
      '1 min',
      faint,
      const Offset(_plotLeft + _plotWidth / 2, baseline),
      0.5,
      textScaler,
    );
    paintText(
      canvas,
      '2 min',
      faint,
      const Offset(_plotLeft + _plotWidth, baseline),
      1,
      textScaler,
    );
  }

  @override
  bool shouldRepaint(_RecoveryPainter old) =>
      old.recovery != recovery ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

class _TrendPainter extends CustomPainter {
  _TrendPainter({required this.points, required this.colors});

  final List<Offset> points;
  final PulseColors colors;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.isEmpty) return;
    Offset at(Offset p) => Offset(p.dx * size.width, (1 - p.dy) * size.height);
    if (points.length > 1) {
      canvas.drawPath(
        Path()..addPolygon([for (final p in points) at(p)], false),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5
          ..strokeCap = StrokeCap.round
          ..strokeJoin = StrokeJoin.round
          ..color = colors.recovery,
      );
    }
    _dot(canvas, at(points.last), 5, colors.recovery, colors.surface1);
  }

  @override
  bool shouldRepaint(_TrendPainter old) =>
      old.points != points || old.colors != colors;
}

// --- What it did ---------------------------------------------------------------------------------------------------

/// The muscles the workout loaded, then its strain, energy and fuel.
class _EffectCard extends StatelessWidget {
  const _EffectCard({required this.effect});

  final EffectView effect;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = effect.note;
    return _Card(
      children: [
        const _HeaderRow(title: 'What it did to you'),
        if (effect.muscles.isNotEmpty)
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final m in effect.muscles)
                Semantics(
                  label: '${m.name} ${m.drop}',
                  excludeSemantics: true,
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      vertical: 6,
                      horizontal: 10,
                    ),
                    decoration: BoxDecoration(
                      color: colors.muscleSoft,
                      borderRadius: BorderRadius.circular(PulseRadius.pill),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Container(
                          width: 8,
                          height: 8,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: m.heavy ? colors.muscle : colors.stateMid,
                          ),
                        ),
                        const SizedBox(width: 6),
                        Text(m.name, style: sansStyle(colors.ink, size: 13)),
                        const SizedBox(width: 6),
                        Text(
                          m.drop,
                          style: numStyle(colors.inkMuted, size: 13),
                        ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        if (note != null) _Note(note),
        ..._figureRows(effect.rows),
      ],
    );
  }
}
