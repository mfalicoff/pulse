// Tests of the golden-test harness itself. Screens' own golden tests live next to the screens' other tests and call
// testDesignCard.
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/theme/pulse_theme.dart';

import 'design_cards.dart';

/// The harness's own captures, kept apart from the screens' so `scripts/design_cards.py record` never takes them.
const _selfTestOutput = 'build/design_cards_selftest';

Uint8List _solid(int pixels, int r, int g, int b) {
  final out = Uint8List(pixels * 4);
  for (var p = 0; p < pixels; p++) {
    out
      ..[p * 4] = r
      ..[p * 4 + 1] = g
      ..[p * 4 + 2] = b
      ..[p * 4 + 3] = 255;
  }
  return out;
}

void main() {
  group('cards.json', () {
    test('every state of every card has a render in both themes', () {
      final cards = DesignCard.all();
      expect(cards, isNotEmpty);
      for (final card in cards.values) {
        expect(card.states, isNotEmpty, reason: card.id);
        for (final state in card.states) {
          for (final theme in designCardThemes) {
            expect(
              card.render(state, theme).existsSync(),
              isTrue,
              reason: '${card.id} $state $theme',
            );
          }
        }
      }
    });

    test('an unknown card is an error', () {
      expect(() => DesignCard.named('no-such-card'), throwsArgumentError);
    });
  });

  group('comparePixels', () {
    test('identical images match with no box', () {
      final a = _solid(4, 10, 20, 30);
      final diff = comparePixels(a, Uint8List.fromList(a), 2, 2);
      expect(diff.differing, 0);
      expect(diff.box, isNull);
      expect(diff.verdict(), 'matches');
    });

    test('a channel at the tolerance is the same, one past it differs', () {
      final card = _solid(2, 100, 100, 100);
      final capture = Uint8List.fromList(card)
        ..[0] = 100 + designCardTolerance
        ..[6] = 100 - designCardTolerance - 1;
      final diff = comparePixels(card, capture, 2, 1);
      expect(diff.differing, 1);
      expect(diff.mask, [0, 1]);
      expect(diff.box, (1, 0, 2, 1));
    });

    test('alpha is ignored', () {
      final card = _solid(1, 0, 0, 0);
      final capture = Uint8List.fromList(card)..[3] = 0;
      expect(comparePixels(card, capture, 1, 1).differing, 0);
    });

    test('matches up to the threshold share of pixels', () {
      // 1000 pixels: 5 differing is 0.5%, the threshold; 6 is over it.
      final card = _solid(1000, 0, 0, 0);
      Uint8List withDiffering(int n) {
        final capture = Uint8List.fromList(card);
        for (var p = 0; p < n; p++) {
          capture[p * 4] = 255;
        }
        return capture;
      }

      expect(
        comparePixels(card, withDiffering(5), 1000, 1).verdict(),
        'matches',
      );
      expect(
        comparePixels(card, withDiffering(6), 1000, 1).verdict(),
        'deviates',
      );
    });

    test('the box bounds every differing pixel', () {
      final card = _solid(16, 0, 0, 0);
      final capture = Uint8List.fromList(card)
        ..[(1 * 4 + 2) * 4] =
            255 // x 2, y 1
        ..[(3 * 4 + 0) * 4 + 2] = 255; // x 0, y 3
      expect(comparePixels(card, capture, 4, 4).box, (0, 1, 3, 4));
    });

    test('images of different sizes are an error', () {
      expect(
        () => comparePixels(_solid(4, 0, 0, 0), _solid(2, 0, 0, 0), 2, 2),
        throwsArgumentError,
      );
    });

    test('the diff draws differing pixels red and the rest grey', () {
      final card = _solid(2, 200, 200, 200);
      final capture = Uint8List.fromList(card)..[4] = 0;
      final diff = comparePixels(card, capture, 2, 1);
      expect(diffPixels(card, capture, diff), [
        200, 200, 200, 255, //
        255, 0, 64, 255,
      ]);
    });
  });

  // The whole pipeline (size, theme, fonts, capture, comparison, files) on the smallest card: a screen that is the
  // card's own render matches it, and a blank one doesn't.
  final tabBar = DesignCard.named('tab-bar');

  testDesignCard(
    'tab-bar',
    (state) => Image.memory(
      state.card.render(state.state, state.theme).readAsBytesSync(),
      width: state.card.width.toDouble(),
      height: state.card.height.toDouble(),
      filterQuality: FilterQuality.none,
    ),
    outputDir: _selfTestOutput,
  );

  testWidgets('a screen that differs from its card deviates', (tester) async {
    final state = DesignCardState(tabBar, 'today', 'dark', 'android');
    await pumpDesignCard(tester, state, ColoredBox(color: PulseColors.dark.bg));
    final result = await compareWithDesignCard(
      tester,
      state,
      outputDir: _selfTestOutput,
    );
    expect(result.verdict, 'deviates');
    expect(result.diff.box, isNotNull);
    expect(
      result.capture.path,
      '$_selfTestOutput/android/tab-bar/today.dark.png',
    );
    expect(result.capture.existsSync(), isTrue);
    expect(result.diffImage!.existsSync(), isTrue);
  });

  testWidgets('loads the design system fonts', (tester) async {
    await tester.runAsync(loadPulseFonts);
    // An unloaded family draws every glyph as a square as wide as the font size; Inter's "i" is far narrower.
    final painter = TextPainter(
      text: TextSpan(
        text: 'i',
        style: TextStyle(fontFamily: PulseFonts.sans, fontSize: 100),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    addTearDown(painter.dispose);
    expect(painter.width, lessThan(50));
  });
}
