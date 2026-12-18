import 'package:flutter_svg/flutter_svg.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';

/// One of the design system's icons, drawn in [color] (by default the ambient [IconTheme] colour, as
/// `currentColor` in the design).
class PulseIconView extends StatelessWidget {
  const PulseIconView(
    this.icon, {
    super.key,
    this.color,
    this.size = 24,
    this.semanticLabel,
  });

  final PulseIcon icon;
  final Color? color;

  /// The icons are drawn on a 24 × 24 grid.
  final double size;

  /// Read by screen readers. Leave it null for a decorative icon next to its own label.
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    final resolved =
        color ?? IconTheme.of(context).color ?? context.pulseColors.ink;
    return SvgPicture.asset(
      icon.asset,
      width: size,
      height: size,
      theme: SvgTheme(currentColor: resolved),
      semanticsLabel: semanticLabel,
      excludeFromSemantics: semanticLabel == null,
    );
  }
}
