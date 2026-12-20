import 'package:flutter_svg/flutter_svg.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';

/// Icons the drafted design cards draw (`design/drafts`) that aren't in the design system's set (`design/icons`)
/// yet. Each is the card's own path, in the system's style: a 24 grid, a 1.75 stroke and round caps and joins.
/// When the design system takes one in, use its [PulseIcon] and drop it here.
enum DraftIcon {
  zones('M4 19.5h16M5 15l4-5 4 3 6-7'),
  units('M4 7h16M4 12h10M4 17h6'),
  bell('M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 20.5h4'),
  phone(
    'M8 3.5h8a1.5 1.5 0 0 1 1.5 1.5v14a1.5 1.5 0 0 1-1.5 1.5H8A1.5 1.5 0 0 1 6.5 19V5A1.5 1.5 0 0 1 8 3.5zM11 17.5h2',
  ),
  tablet(
    'M5.5 3.5h13a1.5 1.5 0 0 1 1.5 1.5v14a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19V5a1.5 1.5 0 0 1 1.5-1.5zM11 17.5h2',
  ),
  download('M12 4v11M7 10.5l5 5 5-5M5 20h14'),
  trash('M5 7h14M10 7V4.5h4V7M7 7l1 13h8l1-13'),
  clock('M12 3.5a8.5 8.5 0 1 1 0 17 8.5 8.5 0 0 1 0-17zM12 7.5V12l3 2'),
  glass('M8 3h8l-.5 6a3.5 3.5 0 0 1-7 0zM12 12.5V20M8.5 20h7'),
  users(
    'M9 11a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM3.5 19.5a5.5 5.5 0 0 1 11 0M16 5.5a3 3 0 0 1 0 5.5M17.5 14a5.5 5.5 0 0 1 3 5.5',
  ),

  /// Today's Settings button.
  gear(
    'M19.1 10.8 21.5 11v2l-2.4.2-1.2 2.9 1.5 1.9-1.4 1.4-1.9-1.5-2.9 1.2-.2 2.4h-2l-.2-2.4-2.9-1.2-1.9 1.5-1.4-1.4 1.5-1.9-1.2-2.9-2.4-.2v-2l2.4-.2 1.2-2.9-1.5-1.9 1.4-1.4 1.9 1.5 2.9-1.2.2-2.4h2l.2 2.4 2.9 1.2 1.9-1.5 1.4 1.4-1.5 1.9zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0z',
  ),

  /// A meal in Today's timeline: the fuel bowl without its steam.
  bowl('M4 11h16a8 8 0 0 1-16 0z'),

  /// The link button over a run's map (the run-detail card).
  link(
    'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
  );

  const DraftIcon(this.path);

  /// The SVG path, on a 24 × 24 grid.
  final String path;

  String get svg =>
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
      'stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="$path"/></svg>';
}

/// A [DraftIcon], drawn in [color] (by default the ambient [IconTheme] colour), like [PulseIconView].
class DraftIconView extends StatelessWidget {
  const DraftIconView(this.icon, {super.key, this.color, this.size = 24});

  final DraftIcon icon;
  final Color? color;
  final double size;

  @override
  Widget build(BuildContext context) {
    final resolved =
        color ?? IconTheme.of(context).color ?? context.pulseColors.ink;
    return SvgPicture.string(
      icon.svg,
      width: size,
      height: size,
      theme: SvgTheme(currentColor: resolved),
      excludeFromSemantics: true,
    );
  }
}
