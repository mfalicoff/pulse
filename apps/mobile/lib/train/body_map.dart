import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';

/// The body map's two figures, as the train card draws them: rounded shapes on a 120 × 214 grid, each one a muscle.
enum BodySide {
  front('Front'),
  back('Back');

  const BodySide(this.label);

  final String label;
}

/// One rounded shape of a figure, on the 120 × 214 grid.
typedef _Shape = ({Muscle muscle, double x, double y, double w, double h});

_Shape _r(Muscle muscle, double x, double y, double w, double h) =>
    (muscle: muscle, x: x, y: y, w: w, h: h);

/// The shapes of each side, in drawing order. A pair of shapes is the left and right muscle.
final Map<BodySide, List<_Shape>> _shapes = {
  BodySide.front: [
    _r(Muscle.frontDelts, 29, 38, 18, 16),
    _r(Muscle.frontDelts, 73, 38, 18, 16),
    _r(Muscle.chest, 42, 38, 17, 21),
    _r(Muscle.chest, 61, 38, 17, 21),
    _r(Muscle.biceps, 24, 56, 11, 24),
    _r(Muscle.biceps, 85, 56, 11, 24),
    _r(Muscle.forearms, 18, 82, 10, 28),
    _r(Muscle.forearms, 92, 82, 10, 28),
    _r(Muscle.abs, 48, 62, 24, 34),
    _r(Muscle.abs, 40, 63, 7, 28),
    _r(Muscle.abs, 73, 63, 7, 28),
    _r(Muscle.quads, 39, 102, 17, 52),
    _r(Muscle.quads, 64, 102, 17, 52),
    _r(Muscle.adductors, 56.5, 104, 7, 30),
    _r(Muscle.calves, 41, 162, 13, 44),
    _r(Muscle.calves, 66, 162, 13, 44),
  ],
  BodySide.back: [
    _r(Muscle.upperBack, 44, 32, 32, 12),
    _r(Muscle.rearDelts, 29, 38, 16, 15),
    _r(Muscle.rearDelts, 75, 38, 16, 15),
    _r(Muscle.upperBack, 47, 46, 26, 14),
    _r(Muscle.lats, 39, 48, 12, 32),
    _r(Muscle.lats, 69, 48, 12, 32),
    _r(Muscle.lowerBack, 52, 62, 16, 30),
    _r(Muscle.triceps, 24, 56, 11, 24),
    _r(Muscle.triceps, 85, 56, 11, 24),
    _r(Muscle.forearms, 18, 82, 10, 28),
    _r(Muscle.forearms, 92, 82, 10, 28),
    _r(Muscle.glutes, 40, 94, 19, 19),
    _r(Muscle.glutes, 61, 94, 19, 19),
    _r(Muscle.hamstrings, 40, 116, 17, 42),
    _r(Muscle.hamstrings, 63, 116, 17, 42),
    _r(Muscle.calves, 41, 162, 14, 40),
    _r(Muscle.calves, 65, 162, 14, 40),
  ],
};

/// The muscles each side shows.
Set<Muscle> musclesOn(BodySide side) => {
  for (final s in _shapes[side]!) s.muscle,
};

/// One figure of the body map, 140 × 250 points: the head in `surface-2`, each muscle in its colour from [colorOf]
/// (null leaves it in `line`, not trained). The muscles in [resting] pulse slowly, twice, unless motion is reduced.
class BodyFigure extends StatefulWidget {
  const BodyFigure({
    super.key,
    required this.side,
    required this.colorOf,
    this.resting = const {},
  });

  final BodySide side;
  final Color? Function(Muscle muscle) colorOf;
  final Set<Muscle> resting;

  static const width = 140.0;
  static const height = 250.0;

  @override
  State<BodyFigure> createState() => _BodyFigureState();
}

class _BodyFigureState extends State<BodyFigure>
    with SingleTickerProviderStateMixin {
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: PulseDurations.ambient,
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (context.pulseMotion.ambient && widget.resting.isNotEmpty) {
      if (!_pulse.isAnimating && _pulse.value == 0) {
        // Twice, then still, as the card's `pulse` animation runs.
        _pulse.repeat(count: 2);
      }
    } else {
      _pulse
        ..stop()
        ..value = 0;
    }
  }

  @override
  void dispose() {
    _pulse.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return CustomPaint(
      size: const Size(BodyFigure.width, BodyFigure.height),
      painter: _BodyPainter(
        side: widget.side,
        colorOf: widget.colorOf,
        resting: widget.resting,
        head: colors.surface2,
        untrained: colors.line,
        pulse: _pulse,
      ),
    );
  }
}

class _BodyPainter extends CustomPainter {
  _BodyPainter({
    required this.side,
    required this.colorOf,
    required this.resting,
    required this.head,
    required this.untrained,
    required this.pulse,
  }) : super(repaint: pulse);

  final BodySide side;
  final Color? Function(Muscle muscle) colorOf;
  final Set<Muscle> resting;
  final Color head;
  final Color untrained;
  final Animation<double> pulse;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 120, size.height / 214);
    final paint = Paint()..isAntiAlias = true;
    paint.color = head;
    canvas
      ..drawCircle(const Offset(60, 16), 11, paint)
      ..drawRRect(
        RRect.fromRectAndRadius(
          const Rect.fromLTWH(55, 26, 10, 9),
          const Radius.circular(3),
        ),
        paint,
      );
    // ease-in-out between full and 0.55 opacity, and back, over each cycle.
    final t = pulse.value;
    final wave = Curves.easeInOut.transform(t < 0.5 ? t * 2 : 2 - t * 2);
    final restingOpacity = 1 - 0.45 * wave;
    for (final s in _shapes[side]!) {
      final color = colorOf(s.muscle) ?? untrained;
      paint.color = resting.contains(s.muscle)
          ? color.withValues(alpha: color.a * restingOpacity)
          : color;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(s.x, s.y, s.w, s.h),
          Radius.circular(s.w < s.h ? s.w / 2 : s.h / 2),
        ),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_BodyPainter old) =>
      old.side != side ||
      old.colorOf != colorOf ||
      old.resting != resting ||
      old.head != head ||
      old.untrained != untrained;
}
