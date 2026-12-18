import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/theme/motion.dart';
import 'package:pulse/theme/pulse_theme.dart';

void main() {
  Future<PulseMotion> motionUnder(
    WidgetTester tester, {
    required bool disableAnimations,
  }) async {
    late PulseMotion motion;
    await tester.pumpWidget(
      MediaQuery(
        data: MediaQueryData(disableAnimations: disableAnimations),
        child: Builder(
          builder: (context) {
            motion = context.pulseMotion;
            return const SizedBox();
          },
        ),
      ),
    );
    return motion;
  }

  testWidgets('full motion uses the tokens', (tester) async {
    final motion = await motionUnder(tester, disableAnimations: false);
    expect(motion.reduced, isFalse);
    expect(motion.duration(PulseDurations.reveal), PulseDurations.reveal);
    expect(motion.curve(PulseCurves.spring), PulseCurves.spring);
    expect(motion.ambient, isTrue);
  });

  testWidgets('reduced motion is instant, linear and still', (tester) async {
    final motion = await motionUnder(tester, disableAnimations: true);
    expect(motion.reduced, isTrue);
    expect(motion.duration(PulseDurations.reveal), Duration.zero);
    expect(
      motion.duration(PulseDurations.base, whenReduced: PulseDurations.quick),
      PulseDurations.quick,
    );
    expect(motion.curve(PulseCurves.spring), Curves.linear);
    expect(motion.ambient, isFalse);
  });

  Future<Widget> pageTransition(
    WidgetTester tester, {
    required bool disableAnimations,
  }) async {
    late Widget transition;
    await tester.pumpWidget(
      MediaQuery(
        data: MediaQueryData(disableAnimations: disableAnimations),
        child: Builder(
          builder: (context) {
            transition = PulseTransition.page(
              context,
              const AlwaysStoppedAnimation(0.5),
              const SizedBox(),
            );
            return const SizedBox();
          },
        ),
      ),
    );
    return transition;
  }

  testWidgets('a screen push fades and rises', (tester) async {
    final transition = await pageTransition(tester, disableAnimations: false);
    expect(transition, isA<AnimatedBuilder>());
  });

  testWidgets('under reduced motion a screen push only fades', (tester) async {
    final transition = await pageTransition(tester, disableAnimations: true);
    expect(transition, isA<FadeTransition>());
  });
}
