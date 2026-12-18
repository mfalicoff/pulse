import 'package:material_ui/material_ui.dart';

import 'tokens.g.dart';

export 'tokens.g.dart';

/// Builds Pulse's [ThemeData] for [brightness] from the generated tokens.
///
/// Product code reads tokens through `context.pulseColors`, `context.pulseShadows`, [PulseTextStyle],
/// [PulseSpacing], [PulseRadius], [PulseDurations] and [PulseCurves]. The Material colour scheme and text theme
/// below only make the stock widgets (scaffold, dividers, selection, the default text style) match the tokens.
ThemeData pulseTheme(Brightness brightness) {
  final dark = brightness == Brightness.dark;
  final colors = dark ? PulseColors.dark : PulseColors.light;
  final shadows = dark ? PulseShadows.dark : PulseShadows.light;

  final scheme = ColorScheme(
    brightness: brightness,
    primary: colors.ink,
    onPrimary: colors.bg,
    secondary: colors.inkMuted,
    onSecondary: colors.bg,
    error: colors.stateLow,
    onError: colors.onAccent,
    surface: colors.surface1,
    onSurface: colors.ink,
    onSurfaceVariant: colors.inkMuted,
    surfaceContainerLowest: colors.bg,
    surfaceContainerLow: colors.surface1,
    surfaceContainer: colors.surface1,
    surfaceContainerHigh: colors.surface2,
    surfaceContainerHighest: colors.surface3,
    outline: colors.line,
    outlineVariant: colors.line,
    scrim: colors.scrim,
    shadow: shadows.sheet.color,
  );

  TextStyle style(PulseTextStyle s, Color color) =>
      s.style.copyWith(color: color);

  final textTheme = TextTheme(
    displayLarge: style(PulseTextStyle.scoreXl, colors.ink),
    displayMedium: style(PulseTextStyle.scoreL, colors.ink),
    displaySmall: style(PulseTextStyle.metric, colors.ink),
    headlineLarge: style(PulseTextStyle.titleL, colors.ink),
    headlineMedium: style(PulseTextStyle.titleL, colors.ink),
    headlineSmall: style(PulseTextStyle.titleM, colors.ink),
    titleLarge: style(PulseTextStyle.titleL, colors.ink),
    titleMedium: style(PulseTextStyle.titleM, colors.ink),
    titleSmall: style(PulseTextStyle.label, colors.ink),
    bodyLarge: style(PulseTextStyle.bodyL, colors.ink),
    bodyMedium: style(PulseTextStyle.body, colors.ink),
    bodySmall: style(PulseTextStyle.label, colors.inkMuted),
    labelLarge: style(PulseTextStyle.label, colors.ink),
    labelMedium: style(PulseTextStyle.label, colors.inkMuted),
    labelSmall: style(PulseTextStyle.overline, colors.inkMuted),
  );

  return ThemeData(
    useMaterial3: true,
    brightness: brightness,
    colorScheme: scheme,
    scaffoldBackgroundColor: colors.bg,
    canvasColor: colors.bg,
    dividerColor: colors.line,
    fontFamily: PulseFonts.sans,
    fontFamilyFallback: PulseFonts.sansFallback,
    textTheme: textTheme,
    dividerTheme: DividerThemeData(color: colors.line, thickness: 1, space: 1),
    textSelectionTheme: TextSelectionThemeData(
      cursorColor: colors.ink,
      selectionHandleColor: colors.ink,
    ),
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {
        TargetPlatform.android: PulsePageTransitionsBuilder(),
        TargetPlatform.iOS: PulsePageTransitionsBuilder(),
      },
    ),
    extensions: [colors, shadows],
  );
}

/// Token access from a [BuildContext].
extension PulseThemeContext on BuildContext {
  /// The colour tokens of the current theme.
  PulseColors get pulseColors => Theme.of(this).extension<PulseColors>()!;

  /// The shadow tokens of the current theme.
  PulseShadows get pulseShadows => Theme.of(this).extension<PulseShadows>()!;
}

/// Screen push for every Material page route: [PulseTransition.page] over [PulseDurations.base].
class PulsePageTransitionsBuilder extends PageTransitionsBuilder {
  const PulsePageTransitionsBuilder();

  @override
  Duration get transitionDuration => PulseDurations.base;

  @override
  Duration get reverseTransitionDuration => PulseDurations.base;

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) => PulseTransition.page(context, animation, child);
}

/// Shared transitions built from the motion tokens.
abstract final class PulseTransition {
  /// A screen arriving: fades in and rises [PulseSpacing.space2] with [PulseCurves.enter], and leaves with
  /// [PulseCurves.exit]. Under reduced motion it only cross-fades, as in the design system's motion patterns.
  static Widget page(
    BuildContext context,
    Animation<double> animation,
    Widget child,
  ) {
    final curved = CurvedAnimation(
      parent: animation,
      curve: PulseCurves.enter,
      reverseCurve: PulseCurves.exit,
    );
    final fade = FadeTransition(opacity: curved, child: child);
    if (MediaQuery.maybeDisableAnimationsOf(context) ?? false) return fade;
    return AnimatedBuilder(
      animation: curved,
      builder: (context, child) => Transform.translate(
        offset: Offset(0, PulseSpacing.space2 * (1 - curved.value)),
        child: child,
      ),
      child: fade,
    );
  }
}
