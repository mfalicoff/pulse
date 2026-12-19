/// Golden-image tests against the design cards.
///
/// A design card (`design/cards`) is a screen as it must look, rendered from the design canvas for every state it
/// lists in the dark and the light theme. [testDesignCard] renders a screen with the card's invented data at the
/// card's size, compares it with the card's render pixel by pixel, writes the capture (and, when it differs, a diff)
/// under `build/design_cards/<platform>/<card>/`, and fails unless it matches. The comparison is the one
/// `scripts/design_cards.py compare` makes, with the same tolerance and threshold, and
/// `scripts/design_cards.py record` turns the captures into the verdicts in `design/visual-comparisons.json`.
///
/// The card's renders are made from the canvas, never from the app, so there is no `--update-goldens` here: when a
/// screen doesn't match, the screen changes, not the card. See `design/cards/README.md`, "Golden tests".
library;

import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/theme/pulse_theme.dart';

/// The repository's `design` folder; tests run from `apps/mobile`.
const designDir = '../../design';

/// Where captures and diffs go, by platform and card. `scripts/design_cards.py record` reads them from here.
const designCardsOutputDir = 'build/design_cards';

/// A pixel differs when one of its colour channels is more than this far from the card's. The same as `TOLERANCE`
/// in `scripts/design_cards.py`.
const designCardTolerance = 24;

/// A screen matches its card when at most this share of its pixels differ. The same as `THRESHOLD` in
/// `scripts/design_cards.py`.
const designCardThreshold = 0.005;

/// The themes every card is rendered in.
const designCardThemes = ['dark', 'light'];

/// The platforms a card's verdict is recorded for, with the [TargetPlatform] each is tested as.
const designCardPlatforms = {
  'android': TargetPlatform.android,
  'ios': TargetPlatform.iOS,
};

/// One card from `design/cards/cards.json`.
class DesignCard {
  const DesignCard({
    required this.id,
    required this.kind,
    required this.width,
    required this.height,
    required this.states,
  });

  factory DesignCard.fromJson(Map<String, dynamic> json) => DesignCard(
    id: json['id'] as String,
    kind: json['kind'] as String,
    width: json['width'] as int,
    height: json['height'] as int,
    states: [
      for (final state in json['states'] as List)
        (state as Map<String, dynamic>)['id'] as String,
    ],
  );

  final String id;

  /// `screen`, `sheet` or `component`.
  final String kind;

  /// The render's size in logical pixels, which is also its size in pixels (renders are 1×).
  final int width;
  final int height;

  /// The state ids, in the card's order.
  final List<String> states;

  /// The card's render of [state] in [theme].
  File render(String state, String theme) =>
      File('$designDir/cards/$id/$state.$theme.png');

  static Map<String, DesignCard>? _all;

  /// Every card, by id.
  static Map<String, DesignCard> all() => _all ??= {
    for (final card
        in (jsonDecode(File('$designDir/cards/cards.json').readAsStringSync())
                as Map<String, dynamic>)['cards']
            as List)
      (card as Map<String, dynamic>)['id'] as String: DesignCard.fromJson(card),
  };

  /// The card [id]; fails when there is no such card.
  static DesignCard named(String id) {
    final card = all()[id];
    if (card == null) {
      throw ArgumentError.value(id, 'id', 'not a card in cards.json');
    }
    return card;
  }

  /// Whether `design/visual-comparisons.json` records a deviation of this card on [platform], open (`follow-up`)
  /// or approved by a human. A recorded deviation is the only thing that lets a screen differ from its card.
  bool hasRecordedDeviation(String platform) {
    final comparisons = jsonDecode(
      File('$designDir/visual-comparisons.json').readAsStringSync(),
    ) as Map<String, dynamic>;
    final entry = (comparisons['cards'] as Map<String, dynamic>)[id] as Map?;
    final deviations = (entry?['deviations'] as List?) ?? const [];
    return deviations.any(
      (d) => ((d as Map)['platforms'] as List).contains(platform),
    );
  }
}

/// What a state of a screen is built for: the card's state, the theme and the platform under test.
class DesignCardState {
  const DesignCardState(this.card, this.state, this.theme, this.platform);

  final DesignCard card;

  /// The card's state id, for example `default` or `legs-not-ready`.
  final String state;

  /// `dark` or `light`.
  final String theme;

  /// `android` or `ios`.
  final String platform;

  Brightness get brightness =>
      theme == 'dark' ? Brightness.dark : Brightness.light;

  @override
  String toString() => '${card.id} $state $theme $platform';
}

/// The pixels that differ between two images of the same size, as [comparePixels] counts them.
class PixelDiff {
  const PixelDiff({
    required this.width,
    required this.height,
    required this.differing,
    required this.mask,
    this.box,
    this.onEdges = 0,
  });

  final int width;
  final int height;

  /// How many pixels differ, leaving out the ones on edges ([onEdges]).
  final int differing;

  /// How many pixels differ only as the anti-aliasing of an edge does, and are left out of [differing].
  final int onEdges;

  /// One byte per pixel: 1 where the pixel differs (and counts), 2 where it differs on an edge (and doesn't).
  final Uint8List mask;

  /// The box the differing pixels fall in (left, top, right, bottom, exclusive), or null when none differ.
  final (int, int, int, int)? box;

  int get total => width * height;

  double get share => total == 0 ? 0 : differing / total;

  /// `matches` when at most [threshold] of the pixels differ, else `deviates`.
  String verdict([double threshold = designCardThreshold]) =>
      share <= threshold ? 'matches' : 'deviates';

  /// One line for the test log, in the words `scripts/design_cards.py compare` prints.
  String describe() {
    final where = box == null
        ? ''
        : ', within (${box!.$1}, ${box!.$2}, ${box!.$3}, ${box!.$4})';
    return '$differing of $total pixels differ '
        '(${(share * 100).toStringAsFixed(2)}%$where; '
        '$onEdges more on edges left out): ${verdict()}';
  }
}

/// Compares two RGBA buffers of [width] × [height] pixels on their colour channels (alpha is ignored, as the
/// renders have none). A pixel differs when any channel is more than [tolerance] away.
///
/// Text rendering may differ from the card (`design/visual-acceptance.md`): Flutter draws glyph edges with more ink
/// than the browser that renders the cards, which alone is about 1% of a text-heavy screen. So a differing pixel is
/// left out when it is only an edge drawn differently, which needs all of these:
///
/// - it is within 1 point of an edge in both images: its 3 × 3 neighbourhood holds two colours more than
///   [tolerance] apart in the card and in the capture;
/// - the capture's colour lies within the range of colours of the card's neighbourhood, and the card's within the
///   capture's, channel by channel and give or take [tolerance]: it is a blend of the colours already there.
///
/// Text in the wrong colour has colours that aren't in the card's neighbourhood, and text that is moved more than a
/// point, or in another size or weight, puts ink where the card has none within a point, so each still differs.
/// `compare_images` in `scripts/design_cards.py` applies the same rule.
PixelDiff comparePixels(
  Uint8List expected,
  Uint8List actual,
  int width,
  int height, {
  int tolerance = designCardTolerance,
}) {
  final pixels = width * height;
  if (expected.length != pixels * 4 || actual.length != pixels * 4) {
    throw ArgumentError(
      'both images must be $width×$height RGBA: '
      'got ${expected.length} and ${actual.length} bytes',
    );
  }
  final (expectedLow, expectedHigh) = _neighbourhood(expected, width, height);
  final (actualLow, actualHigh) = _neighbourhood(actual, width, height);
  bool nearEdge(Uint8List low, Uint8List high, int i) =>
      high[i] - low[i] > tolerance ||
      high[i + 1] - low[i + 1] > tolerance ||
      high[i + 2] - low[i + 2] > tolerance;
  bool within(Uint8List colour, Uint8List low, Uint8List high, int i) {
    for (var c = i; c < i + 3; c++) {
      if (colour[c] < low[c] - tolerance || colour[c] > high[c] + tolerance) {
        return false;
      }
    }
    return true;
  }

  final mask = Uint8List(pixels);
  var differing = 0, onEdges = 0;
  var left = width, top = height, right = 0, bottom = 0;
  for (var p = 0; p < pixels; p++) {
    final i = p * 4;
    if ((expected[i] - actual[i]).abs() <= tolerance &&
        (expected[i + 1] - actual[i + 1]).abs() <= tolerance &&
        (expected[i + 2] - actual[i + 2]).abs() <= tolerance) {
      continue;
    }
    if (nearEdge(expectedLow, expectedHigh, i) &&
        nearEdge(actualLow, actualHigh, i) &&
        within(actual, expectedLow, expectedHigh, i) &&
        within(expected, actualLow, actualHigh, i)) {
      mask[p] = 2;
      onEdges++;
      continue;
    }
    mask[p] = 1;
    differing++;
    final x = p % width, y = p ~/ width;
    left = math.min(left, x);
    top = math.min(top, y);
    right = math.max(right, x + 1);
    bottom = math.max(bottom, y + 1);
  }
  return PixelDiff(
    width: width,
    height: height,
    differing: differing,
    onEdges: onEdges,
    mask: mask,
    box: differing == 0 ? null : (left, top, right, bottom),
  );
}

/// Each pixel's 3 × 3 neighbourhood (clipped at the image's edges): the lowest and the highest value of each
/// channel, as two RGBA buffers.
(Uint8List, Uint8List) _neighbourhood(Uint8List rgba, int width, int height) {
  // Separable: the minimum and maximum along each row, then along each column of those.
  final rowLow = Uint8List(rgba.length), rowHigh = Uint8List(rgba.length);
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      final i = (y * width + x) * 4;
      final from = x > 0 ? i - 4 : i, to = x < width - 1 ? i + 4 : i;
      for (var c = 0; c < 3; c++) {
        final a = rgba[from + c], b = rgba[i + c], d = rgba[to + c];
        rowLow[i + c] = math.min(a, math.min(b, d));
        rowHigh[i + c] = math.max(a, math.max(b, d));
      }
    }
  }
  final low = Uint8List(rgba.length), high = Uint8List(rgba.length);
  final stride = width * 4;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      final i = (y * width + x) * 4;
      final from = y > 0 ? i - stride : i, to = y < height - 1 ? i + stride : i;
      for (var c = 0; c < 3; c++) {
        low[i + c] = math.min(
          rowLow[from + c],
          math.min(rowLow[i + c], rowLow[to + c]),
        );
        high[i + c] = math.max(
          rowHigh[from + c],
          math.max(rowHigh[i + c], rowHigh[to + c]),
        );
      }
    }
  }
  return (low, high);
}

/// The diff image `scripts/design_cards.py compare --diff` draws: the card and the capture blended in grey, with
/// the differing pixels in red (the ones left out on edges stay grey).
Uint8List diffPixels(Uint8List expected, Uint8List actual, PixelDiff diff) {
  final out = Uint8List(diff.total * 4);
  for (var p = 0; p < diff.total; p++) {
    final i = p * 4;
    if (diff.mask[p] == 1) {
      out
        ..[i] = 255
        ..[i + 1] = 0
        ..[i + 2] = 64;
    } else {
      int mid(int c) => (expected[i + c] + actual[i + c]) ~/ 2;
      final grey = (mid(0) * 299 + mid(1) * 587 + mid(2) * 114) ~/ 1000;
      out
        ..[i] = grey
        ..[i + 1] = grey
        ..[i + 2] = grey;
    }
    out[i + 3] = 255;
  }
  return out;
}

Future<void>? _fonts;

/// Loads Inter and Space Grotesk from the app's assets. Widget tests otherwise draw every glyph as a box.
Future<void> loadPulseFonts() => _fonts ??= () async {
  for (final (family, asset) in [
    (PulseFonts.sans, 'assets/fonts/Inter.ttf'),
    (PulseFonts.display, 'assets/fonts/SpaceGrotesk.ttf'),
  ]) {
    await (FontLoader(family)..addFont(rootBundle.load(asset))).load();
  }
}();

/// The result of comparing one appearance of a screen with its card.
class DesignCardComparison {
  const DesignCardComparison(
    this.state,
    this.diff,
    this.capture,
    this.diffImage,
  );

  final DesignCardState state;
  final PixelDiff diff;

  /// The capture written under [designCardsOutputDir].
  final File capture;

  /// The diff image, written only when the screen deviates.
  final File? diffImage;

  String get verdict => diff.verdict();
}

final _boundary = GlobalKey(debugLabel: 'design card');

/// Pumps [screen] as [state] would show it: the card's size at 1×, the theme, no system padding, the target
/// platform, and reduced motion so the screen settles at rest as the card shows it (the card freezes animations at
/// their final frame). Waits for images to load.
Future<void> pumpDesignCard(
  WidgetTester tester,
  DesignCardState state,
  Widget screen,
) async {
  await tester.runAsync(loadPulseFonts);
  tester.view
    ..physicalSize = Size(
      state.card.width.toDouble(),
      state.card.height.toDouble(),
    )
    ..devicePixelRatio = 1
    ..padding = FakeViewPadding.zero
    ..viewPadding = FakeViewPadding.zero;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.accessibilityFeaturesTestValue =
      const FakeAccessibilityFeatures(disableAnimations: true);
  addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);

  await tester.pumpWidget(
    RepaintBoundary(
      key: _boundary,
      child: MaterialApp(
        debugShowCheckedModeBanner: false,
        theme: pulseTheme(state.brightness),
        home: screen,
      ),
    ),
  );
  await tester.runAsync(() async {
    for (final element in find.byType(Image).evaluate()) {
      await precacheImage((element.widget as Image).image, element);
    }
  });
  await tester.pumpAndSettle();
}

/// Captures what [pumpDesignCard] pumped, compares it with the card's render, and writes the capture (and the diff
/// when it deviates) under `<outputDir>/<platform>/<card>/<state>.<theme>.png`.
Future<DesignCardComparison> compareWithDesignCard(
  WidgetTester tester,
  DesignCardState state, {
  String outputDir = designCardsOutputDir,
}) async {
  final card = state.card;
  final boundary =
      _boundary.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final result = await tester.runAsync(() async {
    final image = await boundary.toImage();
    if (image.width != card.width || image.height != card.height) {
      throw StateError(
        '$state: the capture is ${image.width}×${image.height}, '
        'not the card\'s ${card.width}×${card.height}',
      );
    }
    final actual = await _rgba(image);
    final capturePng = await _png(image);
    image.dispose();

    final reference = card.render(state.state, state.theme);
    final codec = await ui.instantiateImageCodec(reference.readAsBytesSync());
    final referenceImage = (await codec.getNextFrame()).image;
    final expected = await _rgba(referenceImage);
    referenceImage.dispose();

    final diff = comparePixels(expected, actual, card.width, card.height);

    final base =
        '$outputDir/${state.platform}/${card.id}/${state.state}.${state.theme}';
    final capture = File('$base.png')
      ..createSync(recursive: true)
      ..writeAsBytesSync(capturePng);
    final diffFile = File('$base.diff.png');
    if (diffFile.existsSync()) diffFile.deleteSync();
    if (diff.verdict() == 'matches') {
      return DesignCardComparison(state, diff, capture, null);
    }
    final diffImage = await _image(
      diffPixels(expected, actual, diff),
      card.width,
      card.height,
    );
    diffFile.writeAsBytesSync(await _png(diffImage));
    diffImage.dispose();
    return DesignCardComparison(state, diff, capture, diffFile);
  });
  return result!;
}

/// Golden tests for a screen against its card: one test per state, theme and platform.
///
/// [build] returns the screen as the state shows it, with the card's invented data (never real health data). It is
/// pumped inside a `MaterialApp` with Pulse's theme for the state's theme; providers and routing are up to it.
/// [states] narrows the card's states while a screen is being built; the verdict needs all of them.
///
/// A test fails when its appearance deviates from the card, unless `design/visual-comparisons.json` records a
/// deviation of the card on that platform (a `follow-up` an agent recorded, or one a human approved). Then it
/// prints the difference and passes, so a recorded deviation doesn't break the build.
void testDesignCard(
  String cardId,
  Widget Function(DesignCardState state) build, {
  Iterable<String>? states,
  String outputDir = designCardsOutputDir,
}) {
  final card = DesignCard.named(cardId);
  final chosen = states?.toList() ?? card.states;
  for (final state in chosen) {
    if (!card.states.contains(state)) {
      throw ArgumentError.value(state, 'states', 'not a state of $cardId');
    }
  }
  group('design card $cardId', () {
    for (final state in chosen) {
      for (final theme in designCardThemes) {
        for (final MapEntry(key: platform, value: target)
            in designCardPlatforms.entries) {
          testWidgets('$state $theme $platform', (tester) async {
            debugDefaultTargetPlatformOverride = target;
            try {
              final appearance = DesignCardState(card, state, theme, platform);
              await pumpDesignCard(tester, appearance, build(appearance));
              final result = await compareWithDesignCard(
                tester,
                appearance,
                outputDir: outputDir,
              );
              final line = '$appearance: ${result.diff.describe()}';
              if (result.verdict == 'matches') return;
              final see = 'see ${result.diffImage!.path}';
              if (card.hasRecordedDeviation(platform)) {
                debugPrint('$line (a recorded deviation; $see)');
                return;
              }
              fail('$line; $see');
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }
    }
  });
}

Future<Uint8List> _rgba(ui.Image image) async =>
    (await image.toByteData(format: ui.ImageByteFormat.rawRgba))!.buffer
        .asUint8List();

Future<Uint8List> _png(ui.Image image) async =>
    (await image.toByteData(format: ui.ImageByteFormat.png))!.buffer
        .asUint8List();

Future<ui.Image> _image(Uint8List rgba, int width, int height) async {
  final buffer = await ui.ImmutableBuffer.fromUint8List(rgba);
  final descriptor = ui.ImageDescriptor.raw(
    buffer,
    width: width,
    height: height,
    pixelFormat: ui.PixelFormat.rgba8888,
  );
  final codec = await descriptor.instantiateCodec();
  final frame = await codec.getNextFrame();
  codec.dispose();
  descriptor.dispose();
  buffer.dispose();
  return frame.image;
}
