import 'package:material_ui/material_ui.dart';

/// Reduced motion for Pulse's animations.
///
/// The operating system's setting (Remove animations on Android, Reduce Motion on iOS) reaches Flutter as
/// [MediaQueryData.disableAnimations]. Every animation asks [PulseMotion.of] before it runs and takes the reduced
/// variant from the design system's motion patterns (`design/source/design-system/Motion.md`): appear at the final
/// value, a cross-fade, or a static state.
@immutable
class PulseMotion {
  const PulseMotion({required this.reduced});

  /// Reads the setting from the nearest [MediaQuery]. Without one, motion is on.
  factory PulseMotion.of(BuildContext context) => PulseMotion(
    reduced: MediaQuery.maybeDisableAnimationsOf(context) ?? false,
  );

  /// Whether the person asked for reduced motion.
  final bool reduced;

  /// [token], or [whenReduced] (instant by default) under reduced motion.
  Duration duration(Duration token, {Duration whenReduced = Duration.zero}) =>
      reduced ? whenReduced : token;

  /// [token], or a linear curve under reduced motion, so nothing overshoots or bounces.
  Curve curve(Curve token) => reduced ? Curves.linear : token;

  /// Whether a looping or ambient animation (the hero glow, the muscle pulse, the sync spinner) may run.
  bool get ambient => !reduced;

  @override
  bool operator ==(Object other) =>
      other is PulseMotion && other.reduced == reduced;

  @override
  int get hashCode => reduced.hashCode;
}

/// Shorthand for [PulseMotion.of].
extension PulseMotionContext on BuildContext {
  PulseMotion get pulseMotion => PulseMotion.of(this);
}
