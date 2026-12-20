/// The design system's cards, lists and sections, as the routines and settings cards draw them.
library;

import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';
import 'pulse_icon.dart';

/// A `surface-1` card with `lg` corners. Cards are flat: a 1px `line` border in the light theme, none in the dark,
/// drawn over the card so nothing moves.
class PulseCard extends StatelessWidget {
  const PulseCard({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.all(PulseSpacing.space4),
    this.radius = PulseRadius.lg,
  });

  final Widget child;
  final EdgeInsetsGeometry padding;

  /// The corners: `lg`, or `xl` for a hero card.
  final double radius;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final light = Theme.of(context).brightness == Brightness.light;
    final radius = BorderRadius.circular(this.radius);
    return Container(
      padding: padding,
      decoration: BoxDecoration(color: colors.surface1, borderRadius: radius),
      foregroundDecoration: light
          ? BoxDecoration(
              borderRadius: radius,
              border: Border.all(color: colors.line),
            )
          : null,
      child: child,
    );
  }
}

/// A list card: rows 16 points in from the card's sides, a 1px `line` divider between them.
class PulseListCard extends StatelessWidget {
  const PulseListCard({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => PulseCard(
    padding: const EdgeInsets.symmetric(horizontal: PulseSpacing.space4),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, row) in children.indexed) ...[
          if (i > 0) const PulseDivider(),
          row,
        ],
      ],
    ),
  );
}

/// A 1px `line` hairline.
class PulseDivider extends StatelessWidget {
  const PulseDivider({super.key});

  @override
  Widget build(BuildContext context) =>
      Container(height: 1, color: context.pulseColors.line);
}

/// A list row: 14 points above and below, its parts 12 points apart and centred. Tappable when [onTap] is set.
class PulseRow extends StatelessWidget {
  const PulseRow({
    super.key,
    required this.children,
    this.onTap,
    this.semanticLabel,
  });

  final List<Widget> children;
  final VoidCallback? onTap;

  /// What a screen reader says for the whole row, when it is a button.
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    Widget row = Padding(
      padding: const EdgeInsets.symmetric(vertical: 14),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 24),
        child: Row(
          children: [
            for (final (i, child) in children.indexed) ...[
              if (i > 0) const SizedBox(width: PulseSpacing.space3),
              child,
            ],
          ],
        ),
      ),
    );
    if (onTap != null) {
      row = Semantics(
        button: true,
        label: semanticLabel,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: row,
        ),
      );
    }
    return row;
  }
}

/// A section: its overline (and an optional note at the right, on the same baseline), then [child] 8 points under.
class PulseSection extends StatelessWidget {
  const PulseSection({
    super.key,
    required this.title,
    required this.child,
    this.trailing,
  });

  final String title;
  final Widget child;

  /// A 13-point note at the right of the overline, such as "sets × reps".
  final String? trailing;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final overline = PulseOverline(title);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (trailing == null)
          overline
        else
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              overline,
              const SizedBox(width: PulseSpacing.space2),
              Expanded(
                child: Text(
                  trailing!,
                  style: noteStyle(colors, 13),
                  textAlign: TextAlign.right,
                ),
              ),
            ],
          ),
        const SizedBox(height: PulseSpacing.space2),
        child,
      ],
    );
  }

  /// A small note in `ink-muted` on the cards' 22-point line, as a span in running text is.
  static TextStyle noteStyle(PulseColors colors, double size) => PulseTextStyle
      .body
      .style
      .copyWith(fontSize: size, height: 22 / size, color: colors.inkMuted);
}

/// The 11-point uppercase kicker in `ink-muted`.
class PulseOverline extends StatelessWidget {
  const PulseOverline(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Semantics(
    header: true,
    child: Text(
      PulseTextStyle.overline.text(text),
      style: PulseTextStyle.overline.style.copyWith(
        color: context.pulseColors.inkMuted,
      ),
    ),
  );
}

/// The 16-point chevron at the end of a row that opens something.
class PulseChevron extends StatelessWidget {
  const PulseChevron({super.key});

  @override
  Widget build(BuildContext context) => PulseIconView(
    PulseIcon.chevronRight,
    size: 16,
    color: context.pulseColors.inkMuted,
  );
}

/// A pill badge: 12-point semibold text on a soft fill, such as "Next" or "1 to map".
class PulseBadge extends StatelessWidget {
  const PulseBadge(
    this.label, {
    super.key,
    required this.ink,
    required this.fill,
  });

  final String label;
  final Color ink;
  final Color fill;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(vertical: 4, horizontal: 10),
    decoration: BoxDecoration(
      color: fill,
      borderRadius: BorderRadius.circular(PulseRadius.pill),
    ),
    child: Text(
      label,
      maxLines: 1,
      style: PulseTextStyle.body.style.copyWith(
        fontSize: 12,
        height: 22 / 12,
        fontWeight: FontWeight.w600,
        fontVariations: const [FontVariation('wght', 600)],
        color: ink,
      ),
    ),
  );
}

/// A row's title (15 points, semibold, `ink`) over up to two 13-point lines in `ink-muted` (or their own colour).
class PulseRowText extends StatelessWidget {
  const PulseRowText({
    super.key,
    required this.title,
    this.lines = const [],
    this.badges = const [],
  });

  final String title;

  /// The lines under the title, each with its colour (`ink-muted` when null).
  final List<(String, Color?)> lines;

  /// Badges after the title, 8 points apart.
  final List<Widget> badges;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final titleText = Text(title, style: titleStyle(colors));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (badges.isEmpty)
          titleText
        else
          Row(
            children: [
              Flexible(child: titleText),
              for (final badge in badges) ...[
                const SizedBox(width: PulseSpacing.space2),
                badge,
              ],
            ],
          ),
        for (final (line, colour) in lines)
          Text(line, style: subStyle(colors, colour)),
      ],
    );
  }

  static TextStyle titleStyle(PulseColors colors) =>
      PulseTextStyle.body.style.copyWith(
        fontWeight: FontWeight.w600,
        fontVariations: const [FontVariation('wght', 600)],
        color: colors.ink,
      );

  static TextStyle subStyle(PulseColors colors, [Color? colour]) =>
      PulseTextStyle.label.style.copyWith(
        fontWeight: FontWeight.w400,
        fontVariations: const [FontVariation('wght', 400)],
        color: colour ?? colors.inkMuted,
      );
}
