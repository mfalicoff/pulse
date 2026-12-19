import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'routes.dart';

/// The first screen of onboarding (the welcome card): the score rings, what Pulse does, and the way in. Both
/// actions open the server address, which leads on to signing in or creating an account.
class WelcomeScreen extends StatefulWidget {
  const WelcomeScreen({super.key});

  @override
  State<WelcomeScreen> createState() => _WelcomeScreenState();
}

class _WelcomeScreenState extends State<WelcomeScreen>
    with SingleTickerProviderStateMixin {
  /// The whole entrance: rings pop in and fill over `dur-reveal` with the spring, one after another, then the text
  /// and the buttons rise. Under reduced motion everything is at rest from the start.
  late final AnimationController _entrance = AnimationController(
    vsync: this,
    duration: _entranceLength,
  );

  static const _entranceLength = Duration(milliseconds: 1300);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (context.pulseMotion.reduced) {
      _entrance.value = 1;
    } else if (!_entrance.isAnimating && _entrance.value == 0) {
      _entrance.forward();
    }
  }

  @override
  void dispose() {
    _entrance.dispose();
    super.dispose();
  }

  /// The part of the entrance that starts [delay] in and lasts [length], on [curve].
  Animation<double> _part(Duration delay, Duration length, Curve curve) {
    final total = _entranceLength.inMilliseconds;
    final start = delay.inMilliseconds / total;
    final end = math.min(1.0, start + length.inMilliseconds / total);
    return CurvedAnimation(
      parent: _entrance,
      curve: Interval(start, end, curve: curve),
    );
  }

  Widget _rise(int delayMs, Widget child, {int lengthMs = 320}) {
    final t = _part(
      Duration(milliseconds: delayMs),
      Duration(milliseconds: lengthMs),
      PulseCurves.enter,
    );
    return AnimatedBuilder(
      animation: t,
      builder: (context, child) => Opacity(
        opacity: t.value,
        child: Transform.translate(
          offset: Offset(0, PulseSpacing.space3 * (1 - t.value)),
          child: child,
        ),
      ),
      child: child,
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final text = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _rise(
          300,
          Semantics(
            header: true,
            child: Text(
              'Pulse',
              style: PulseTextStyle.scoreXl.style.copyWith(
                fontSize: 48,
                height: 52 / 48,
                fontWeight: FontWeight.w700,
                fontVariations: const [FontVariation('wght', 700)],
                letterSpacing: 48 * -0.03,
                color: colors.ink,
              ),
            ),
          ),
        ),
        const SizedBox(height: PulseSpacing.space3),
        _rise(
          380,
          Text(
            'Train, recover and eat by your own baseline.',
            style: PulseTextStyle.titleM.style.copyWith(
              fontSize: 22,
              height: 30 / 22,
              fontWeight: FontWeight.w500,
              fontVariations: const [FontVariation('wght', 500)],
              letterSpacing: 0,
              color: colors.ink,
            ),
          ),
        ),
        const SizedBox(height: PulseSpacing.space3),
        _rise(
          460,
          Text(
            'Pulse reads your watch, your food log and your workouts, learns what normal looks like for you over '
            'two weeks, then tells you what today is good for.',
            style: PulseTextStyle.body.style.copyWith(color: colors.inkMuted),
          ),
        ),
      ],
    );
    return Scaffold(
      body: CustomScrollView(
        slivers: [
          SliverFillRemaining(
            hasScrollBody: false,
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                PulseSpacing.space4,
                math.max(56, padding.top + PulseSpacing.space2),
                PulseSpacing.space4,
                math.max(40, padding.bottom + PulseSpacing.space4),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        // The rings take up to 360 points and give way first when the screen is short, as the
                        // card's flex layout does. They are placed on a 390-point wide screen, centred on wider
                        // ones, and run to the screen's edges.
                        Flexible(
                          child: _NoIntrinsicHeight(
                            child: ConstrainedBox(
                              constraints: const BoxConstraints(maxHeight: 360),
                              child: ClipRect(
                                child: OverflowBox(
                                  alignment: Alignment.topCenter,
                                  maxWidth: double.infinity,
                                  maxHeight: 360,
                                  child: SizedBox(
                                    width: 390,
                                    height: 360,
                                    child: _Illustration(part: _part),
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(height: PulseSpacing.space6),
                        text,
                        const SizedBox(height: PulseSpacing.space6),
                      ],
                    ),
                  ),
                  const SizedBox(height: PulseSpacing.space6),
                  _rise(
                    560,
                    Column(
                      children: [
                        PulseButton(
                          label: 'Get started',
                          onPressed: () =>
                              context.push(OnboardingRoutes.server),
                        ),
                        const SizedBox(height: PulseSpacing.space2),
                        PulseButton(
                          label: 'I already have an account',
                          kind: PulseButtonKind.ghost,
                          onPressed: () =>
                              context.push(OnboardingRoutes.server),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Reports no intrinsic height, so the scroll view sizes the welcome page by its text and buttons, and the rings
/// take whatever room is left, up to their 360 points.
class _NoIntrinsicHeight extends SingleChildRenderObjectWidget {
  const _NoIntrinsicHeight({required super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderNoIntrinsicHeight();
}

class _RenderNoIntrinsicHeight extends RenderProxyBox {
  @override
  double computeMinIntrinsicHeight(double width) => 0;

  @override
  double computeMaxIntrinsicHeight(double width) => 0;
}

typedef _Part = Animation<double> Function(
  Duration delay,
  Duration length,
  Curve curve,
);

/// The score rings and tiles above the title, in the score colours, as the welcome card places them on a 390-point
/// wide screen. Decorative: screen readers skip it.
class _Illustration extends StatelessWidget {
  const _Illustration({required this.part});

  final _Part part;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    // (left, top, diameter, stroke, colour, filled share, delay in ms)
    final rings = [
      (40.0, 70.0, 150.0, 14.0, c.recovery, 0.82, 0),
      (200.0, 30.0, 120.0, 12.0, c.strain, 0.64, 120),
      (210.0, 170.0, 100.0, 10.0, c.sleep, 0.88, 240),
      (60.0, 230.0, 90.0, 9.0, c.fuel, 0.71, 360),
    ];
    // (left, top, size, radius, colour, delay in ms)
    final tiles = [
      (160.0, 260.0, 54.0, 14.0, c.muscleSoft, 300),
      (300.0, 300.0, 28.0, 8.0, c.muscle, 420),
      (20.0, 30.0, 24.0, PulseRadius.pill, c.recoverySoft, 200),
    ];
    return ExcludeSemantics(
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          for (final (left, top, size, stroke, color, share, delay) in rings)
            Positioned(
              left: left,
              top: top,
              width: size,
              height: size,
              child: _PoppingRing(
                pop: part(
                  Duration(milliseconds: delay),
                  PulseDurations.reveal,
                  PulseCurves.spring,
                ),
                stroke: stroke,
                track: c.surface2,
                color: color,
                share: share,
              ),
            ),
          for (final (left, top, size, radius, color, delay) in tiles)
            Positioned(
              left: left,
              top: top,
              width: size,
              height: size,
              child: _RisingTile(
                rise: part(
                  Duration(milliseconds: delay),
                  const Duration(milliseconds: 600),
                  PulseCurves.enter,
                ),
                radius: radius,
                color: color,
              ),
            ),
        ],
      ),
    );
  }
}

class _PoppingRing extends StatelessWidget {
  const _PoppingRing({
    required this.pop,
    required this.stroke,
    required this.track,
    required this.color,
    required this.share,
  });

  final Animation<double> pop;
  final double stroke;
  final Color track;
  final Color color;
  final double share;

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: pop,
    builder: (context, _) {
      final t = pop.value;
      return Opacity(
        opacity: t.clamp(0.0, 1.0),
        child: Transform.scale(
          scale: 0.6 + 0.4 * t,
          child: CustomPaint(
            painter: _RingPainter(
              stroke: stroke,
              track: track,
              color: color,
              share: (share * t).clamp(0.0, 1.0),
            ),
          ),
        ),
      );
    },
  );
}

class _RisingTile extends StatelessWidget {
  const _RisingTile({
    required this.rise,
    required this.radius,
    required this.color,
  });

  final Animation<double> rise;
  final double radius;
  final Color color;

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: rise,
    builder: (context, child) => Opacity(
      opacity: rise.value,
      child: Transform.translate(
        offset: Offset(0, PulseSpacing.space3 * (1 - rise.value)),
        child: child,
      ),
    ),
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: color,
        borderRadius: BorderRadius.circular(radius),
      ),
    ),
  );
}

/// A score ring: a full track, and the filled share clockwise from twelve o'clock with round ends.
class _RingPainter extends CustomPainter {
  const _RingPainter({
    required this.stroke,
    required this.track,
    required this.color,
    required this.share,
  });

  final double stroke;
  final Color track;
  final Color color;
  final double share;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = (Offset.zero & size).deflate(stroke / 2);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke;
    canvas.drawOval(rect, paint..color = track);
    if (share <= 0) return;
    canvas.drawArc(
      rect,
      -math.pi / 2,
      2 * math.pi * share,
      false,
      paint
        ..color = color
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(_RingPainter old) =>
      old.share != share ||
      old.color != color ||
      old.track != track ||
      old.stroke != stroke;
}
