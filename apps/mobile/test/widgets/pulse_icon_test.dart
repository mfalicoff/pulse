import 'package:flutter_svg/flutter_svg.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/widgets/pulse_icon.dart';

void main() {
  testWidgets('draws an icon in the given colour', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: pulseTheme(Brightness.dark),
        home: PulseIconView(
          PulseIcon.heart,
          color: PulseColors.dark.recovery,
          semanticLabel: 'HRV',
        ),
      ),
    );
    final svg = tester.widget<SvgPicture>(find.byType(SvgPicture));
    expect(svg.width, 24);
    expect(
      (svg.bytesLoader as SvgAssetLoader).theme!.currentColor,
      PulseColors.dark.recovery,
    );
    expect(find.bySemanticsLabel('HRV'), findsOneWidget);
  });

  testWidgets('defaults to the ambient icon colour', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: pulseTheme(Brightness.light),
        home: IconTheme(
          data: IconThemeData(color: PulseColors.light.inkMuted),
          child: const PulseIconView(PulseIcon.today),
        ),
      ),
    );
    final svg = tester.widget<SvgPicture>(find.byType(SvgPicture));
    expect(
      (svg.bytesLoader as SvgAssetLoader).theme!.currentColor,
      PulseColors.light.inkMuted,
    );
  });

  test('every icon has an asset', () {
    for (final icon in PulseIcon.values) {
      expect(
        icon.asset,
        'assets/icons/${icon.name.replaceAllMapped(RegExp('[A-Z]'), (m) => '-${m[0]!.toLowerCase()}')}.svg',
      );
    }
  });
}
