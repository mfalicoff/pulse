import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/theme/pulse_theme.dart';

Color _hex(String rrggbbaa) {
  final v = int.parse(rrggbbaa.substring(1), radix: 16);
  return Color(((v & 0xff) << 24) | (v >> 8));
}

void main() {
  final tokens = jsonDecode(
    File('../../design/tokens.json').readAsStringSync(),
  ) as Map<String, dynamic>;
  Color token(String name, String theme) =>
      _hex(((tokens['color'] as Map)[name] as Map)['value'][theme] as String);

  for (final (brightness, theme, colors) in [
    (Brightness.dark, 'dark', PulseColors.dark),
    (Brightness.light, 'light', PulseColors.light),
  ]) {
    group('$theme theme', () {
      final data = pulseTheme(brightness);

      test('carries the token extensions', () {
        expect(data.brightness, brightness);
        expect(data.extension<PulseColors>(), colors);
        expect(
          data.extension<PulseShadows>(),
          theme == 'dark' ? PulseShadows.dark : PulseShadows.light,
        );
      });

      test('matches the token colours', () {
        expect(data.scaffoldBackgroundColor, token('bg', theme));
        expect(colors.bg, token('bg', theme));
        expect(colors.surface1, token('surface-1', theme));
        expect(colors.inkMuted, token('ink-muted', theme));
        expect(colors.scrim, token('scrim', theme));
        expect(data.colorScheme.surface, token('surface-1', theme));
        expect(data.colorScheme.onSurface, token('ink', theme));
        expect(data.dividerColor, token('line', theme));
      });

      test('uses the token text styles in ink', () {
        expect(data.textTheme.bodyMedium!.fontSize, 15);
        expect(data.textTheme.bodyMedium!.fontFamily, PulseFonts.sans);
        expect(data.textTheme.bodyMedium!.color, token('ink', theme));
        expect(data.textTheme.displayLarge!.fontFamily, PulseFonts.display);
        expect(data.textTheme.labelMedium!.color, token('ink-muted', theme));
      });

      test('pushes screens with the motion tokens', () {
        final builder =
            data.pageTransitionsTheme.builders[TargetPlatform.android]!;
        expect(builder, isA<PulsePageTransitionsBuilder>());
        expect(builder.transitionDuration, PulseDurations.base);
        expect(
          data.pageTransitionsTheme.builders[TargetPlatform.iOS],
          isA<PulsePageTransitionsBuilder>(),
        );
      });
    });
  }

  test('numerals use tabular figures; the overline is uppercase', () {
    for (final style in [
      PulseTextStyle.scoreXl,
      PulseTextStyle.scoreL,
      PulseTextStyle.metric,
    ]) {
      expect(
        style.style.fontFeatures,
        contains(const FontFeature.tabularFigures()),
      );
    }
    expect(PulseTextStyle.overline.uppercase, isTrue);
    expect(PulseTextStyle.overline.text('Today'), 'TODAY');
    expect(PulseTextStyle.body.text('Today'), 'Today');
  });

  test('weights drive the variable font axis', () {
    for (final style in PulseTextStyle.values) {
      final weight = style.style.fontWeight!.value;
      expect(style.style.fontVariations, [
        FontVariation('wght', weight.toDouble()),
      ]);
    }
  });

  test('spacing, radii, durations and curves match the tokens', () {
    expect(PulseSpacing.space4, 16);
    expect(PulseRadius.lg, 22);
    expect(PulseRadius.pill, 999);
    expect(PulseDurations.quick, const Duration(milliseconds: 200));
    expect(PulseDurations.reveal, const Duration(milliseconds: 900));
    expect(PulseCurves.spring, const Cubic(0.34, 1.4, 0.64, 1));
  });

  test('the colour extension interpolates for theme changes', () {
    final mid = PulseColors.dark.lerp(PulseColors.light, 0.5);
    expect(mid.bg, Color.lerp(PulseColors.dark.bg, PulseColors.light.bg, 0.5));
    expect(PulseColors.dark.lerp(null, 0.5), PulseColors.dark);
    expect(
      PulseColors.dark.copyWith(bg: PulseColors.light.bg).bg,
      PulseColors.light.bg,
    );
    expect(PulseColors.dark.copyWith().ink, PulseColors.dark.ink);
  });
}
