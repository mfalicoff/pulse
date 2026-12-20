/// The pieces the settings and admin screens share, as their design cards draw them: the page, sections with an
/// overline, lists of hairline rows on `surface-1`, cards, badges, switches and segmented controls.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../onboarding/onboarding_layout.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_icon.dart';

/// Text styles of the settings cards.
abstract final class SettingsText {
  /// A row's title: 15 on 22, semibold.
  static TextStyle title(PulseColors c, {Color? color, double size = 15}) =>
      PulseTextStyle.body.style.copyWith(
        fontSize: size,
        height: 22 / size,
        fontWeight: FontWeight.w600,
        fontVariations: const [FontVariation('wght', 600)],
        color: color ?? c.ink,
      );

  /// A row's second line, and notes: 13 on 18 in `ink-muted`.
  static TextStyle sub(PulseColors c, {Color? color}) =>
      PulseTextStyle.label.style.copyWith(
        height: 18 / 13,
        fontWeight: FontWeight.w400,
        fontVariations: const [FontVariation('wght', 400)],
        color: color ?? c.inkMuted,
      );

  /// A row's value: 15 on 22 in `ink-muted`.
  static TextStyle value(PulseColors c, {Color? color}) =>
      PulseTextStyle.body.style.copyWith(color: color ?? c.inkMuted);

  /// Body text: 15 on 22.
  static TextStyle body(PulseColors c, {Color? color}) =>
      PulseTextStyle.body.style.copyWith(color: color ?? c.ink);

  /// A small action in a row, such as Sign out or Revoke: 14, semibold, `state-low`.
  static TextStyle action(PulseColors c) => PulseTextStyle.body.style.copyWith(
    fontSize: 14,
    height: 22 / 14,
    fontWeight: FontWeight.w600,
    fontVariations: const [FontVariation('wght', 600)],
    color: c.stateLow,
  );

  /// Space Grotesk with tabular figures at [size], for numbers and codes.
  static TextStyle numerals(
    PulseColors c, {
    double size = 15,
    double height = 22,
    FontWeight weight = FontWeight.w400,
    double tracking = 0,
    Color? color,
  }) => PulseTextStyle.metric.style.copyWith(
    fontSize: size,
    height: height / size,
    fontWeight: weight,
    fontVariations: [FontVariation('wght', weight.value.toDouble())],
    letterSpacing: size * tracking,
    color: color ?? c.ink,
  );
}

/// A settings page: the back link, the title, an optional lede, the content 24 points apart and, when given, a
/// footer at the bottom of the screen. The content scrolls when it is taller than the screen.
class SettingsPage extends StatelessWidget {
  const SettingsPage({
    super.key,
    required this.back,
    required this.onBack,
    required this.title,
    this.lede,
    this.ledeSize = 15,
    this.ledeGap = PulseSpacing.space4,
    required this.children,
    this.footer,
  });

  /// The back link's label: where it goes.
  final String back;
  final VoidCallback onBack;
  final String title;
  final String? lede;

  /// The lede's font size, on a 22-point line.
  final double ledeSize;

  /// The space between the title and the lede.
  final double ledeGap;
  final List<Widget> children;

  /// Pinned to the bottom of the screen, under the content.
  final Widget? footer;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    return Scaffold(
      body: CustomScrollView(
        slivers: [
          SliverFillRemaining(
            hasScrollBody: false,
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                PulseSpacing.space4,
                math.max(
                  PulseSpacing.space12,
                  padding.top + PulseSpacing.space2,
                ),
                PulseSpacing.space4,
                math.max(
                  PulseSpacing.space8,
                  padding.bottom + PulseSpacing.space4,
                ),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  BackLink(label: back, onTap: onBack),
                  const SizedBox(height: PulseSpacing.space1),
                  Semantics(
                    header: true,
                    child: Text(
                      title,
                      style: PulseTextStyle.titleL.style.copyWith(
                        color: colors.ink,
                      ),
                    ),
                  ),
                  if (lede case final lede?) ...[
                    // The cards pull the lede closer than the 24 between sections.
                    SizedBox(height: ledeGap),
                    Text(
                      lede,
                      style: SettingsText.body(
                        colors,
                        color: colors.inkMuted,
                      ).copyWith(fontSize: ledeSize, height: 22 / ledeSize),
                    ),
                  ],
                  for (final child in children) ...[
                    const SizedBox(height: PulseSpacing.space6),
                    child,
                  ],
                  if (footer case final footer?) ...[
                    const SizedBox(height: PulseSpacing.space6),
                    const Spacer(),
                    const SizedBox(height: PulseSpacing.space6),
                    footer,
                  ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// An overline over its content, 8 points apart.
class SettingsSection extends StatelessWidget {
  const SettingsSection({super.key, required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    mainAxisSize: MainAxisSize.min,
    children: [
      Semantics(header: true, child: SettingsOverline(title)),
      const SizedBox(height: PulseSpacing.space2),
      child,
    ],
  );
}

/// An overline: 11 points, semibold, tracked, in capitals and `ink-muted`.
class SettingsOverline extends StatelessWidget {
  const SettingsOverline(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    PulseTextStyle.overline.text(text),
    style: PulseTextStyle.overline.style.copyWith(
      color: context.pulseColors.inkMuted,
    ),
  );
}

/// A 13-point note in `ink-muted`.
class SettingsNote extends StatelessWidget {
  const SettingsNote(this.text, {super.key, this.textAlign});

  final String text;
  final TextAlign? textAlign;

  @override
  Widget build(BuildContext context) => Text(
    text,
    textAlign: textAlign,
    style: SettingsText.sub(context.pulseColors),
  );
}

/// The `surface-1` block the cards draw with `lg` corners: flat, with a 1-point `line` border in the light theme
/// and none in the dark, drawn over it so nothing moves.
class SettingsSurface extends StatelessWidget {
  const SettingsSurface({
    super.key,
    required this.child,
    this.padding = EdgeInsets.zero,
    this.color,
  });

  final Widget child;
  final EdgeInsetsGeometry padding;

  /// The fill, `surface-1` by default.
  final Color Function(PulseColors colors)? color;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final fill = color?.call(colors) ?? colors.surface1;
    final light = Theme.of(context).brightness == Brightness.light;
    final radius = BorderRadius.circular(PulseRadius.lg);
    return Container(
      foregroundDecoration: light && fill == colors.surface1
          ? BoxDecoration(
              borderRadius: radius,
              border: Border.all(color: colors.line),
            )
          : null,
      child: Material(
        color: fill,
        borderRadius: radius,
        clipBehavior: Clip.antiAlias,
        child: Padding(padding: padding, child: child),
      ),
    );
  }
}

/// A list on `surface-1`: rows 16 points in from its sides, a `line` hairline between them.
class SettingsList extends StatelessWidget {
  const SettingsList({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final line = context.pulseColors.line;
    return SettingsSurface(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (i, row) in children.indexed) ...[
            if (i > 0)
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: PulseSpacing.space4,
                ),
                child: ColoredBox(
                  color: line,
                  child: const SizedBox(height: 1),
                ),
              ),
            row,
          ],
        ],
      ),
    );
  }
}

/// A card on `surface-1`: 16 points of padding, its children [gap] apart.
class SettingsCard extends StatelessWidget {
  const SettingsCard({
    super.key,
    required this.children,
    this.gap = PulseSpacing.space3,
  });

  final List<Widget> children;
  final double gap;

  @override
  Widget build(BuildContext context) => SettingsSurface(
    padding: const EdgeInsets.all(PulseSpacing.space4),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        for (final (i, child) in children.indexed) ...[
          if (i > 0) SizedBox(height: gap),
          child,
        ],
      ],
    ),
  );
}

/// A row of a [SettingsList]: an optional leading tile, the title over an optional second line, an optional
/// value, a trailing control and a chevron when it opens something.
class SettingsRow extends StatelessWidget {
  const SettingsRow({
    super.key,
    this.leading,
    required this.title,
    this.titleColor,
    this.titleSize = 15,
    this.titleWeight = FontWeight.w600,
    this.badge,
    this.subtitle,
    this.subtitleColor,
    this.extra,
    this.value,
    this.valueColor,
    this.trailing,
    this.onTap,
    this.chevron,
    this.verticalPadding = 14,
    this.semanticLabel,
  });

  final Widget? leading;
  final String title;
  final Color Function(PulseColors colors)? titleColor;
  final double titleSize;
  final FontWeight titleWeight;

  /// Shown after the title, such as "This phone".
  final String? badge;
  final String? subtitle;
  final Color Function(PulseColors colors)? subtitleColor;

  /// A third line under the subtitle.
  final Widget? extra;
  final String? value;
  final Color Function(PulseColors colors)? valueColor;

  /// A control at the end of the row, such as a switch.
  final Widget? trailing;
  final VoidCallback? onTap;

  /// Whether to draw the chevron; by default when [onTap] is set and there is no [trailing] control.
  final bool? chevron;
  final double verticalPadding;
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final titleStyle =
        SettingsText.title(
          c,
          color: titleColor?.call(c),
          size: titleSize,
        ).copyWith(
          fontWeight: titleWeight,
          fontVariations: [FontVariation('wght', titleWeight.value.toDouble())],
        );
    final titleText = Text(title, style: titleStyle);
    final showChevron = chevron ?? (onTap != null && trailing == null);
    final row = Padding(
      padding: EdgeInsets.symmetric(
        horizontal: PulseSpacing.space4,
        vertical: verticalPadding,
      ),
      child: Row(
        children: [
          if (leading case final leading?) ...[
            leading,
            const SizedBox(width: PulseSpacing.space3),
          ],
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                if (badge case final badge?)
                  Row(
                    children: [
                      Flexible(child: titleText),
                      const SizedBox(width: PulseSpacing.space2),
                      SettingsBadge(badge),
                    ],
                  )
                else
                  titleText,
                if (subtitle case final subtitle?)
                  Text(
                    subtitle,
                    style: SettingsText.sub(c, color: subtitleColor?.call(c)),
                  ),
                ?extra,
              ],
            ),
          ),
          if (value case final value?) ...[
            const SizedBox(width: PulseSpacing.space3),
            Text(
              value,
              maxLines: 1,
              style: SettingsText.value(c, color: valueColor?.call(c)),
            ),
          ],
          if (trailing case final trailing?) ...[
            const SizedBox(width: PulseSpacing.space3),
            trailing,
          ],
          if (showChevron) ...[
            const SizedBox(width: PulseSpacing.space3),
            PulseIconView(PulseIcon.chevronRight, size: 16, color: c.inkMuted),
          ],
        ],
      ),
    );
    if (onTap == null) {
      return Semantics(container: true, label: semanticLabel, child: row);
    }
    return Semantics(
      button: true,
      label: semanticLabel,
      child: InkWell(onTap: onTap, child: row),
    );
  }
}

/// A 40-point tile with `md`-ish 12-point corners and a 20-point icon, `surface-2` by default.
class SettingsIconTile extends StatelessWidget {
  const SettingsIconTile({
    super.key,
    required this.icon,
    this.background,
    this.color,
  });

  /// A [PulseIconView] or a `DraftIconView`; drawn in [color].
  final Widget icon;
  final Color Function(PulseColors colors)? background;
  final Color Function(PulseColors colors)? color;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Container(
      width: 40,
      height: 40,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: background?.call(c) ?? c.surface2,
        borderRadius: BorderRadius.circular(12),
      ),
      child: IconTheme.merge(
        data: IconThemeData(color: color?.call(c) ?? c.ink, size: 20),
        child: SizedBox.square(dimension: 20, child: icon),
      ),
    );
  }
}

/// A round `surface-2` avatar with an initial in Space Grotesk.
class SettingsAvatar extends StatelessWidget {
  const SettingsAvatar(
    this.name, {
    super.key,
    this.size = 40,
    this.fontSize = 16,
  });

  final String name;
  final double size;
  final double fontSize;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final initial = name.isEmpty ? '' : name.characters.first.toUpperCase();
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(color: c.surface2, shape: BoxShape.circle),
      child: Text(
        initial,
        style: SettingsText.numerals(
          c,
          size: fontSize,
          height: fontSize * 1.25,
          weight: FontWeight.w600,
        ),
      ),
    );
  }
}

/// A pill: 12 points, semibold, `ink-muted` on `surface-2`.
class SettingsBadge extends StatelessWidget {
  const SettingsBadge(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      decoration: BoxDecoration(
        color: c.surface2,
        borderRadius: BorderRadius.circular(PulseRadius.pill),
      ),
      child: Text(
        text,
        maxLines: 1,
        style: PulseTextStyle.body.style.copyWith(
          fontSize: 12,
          height: 22 / 12,
          fontWeight: FontWeight.w600,
          fontVariations: const [FontVariation('wght', 600)],
          color: c.inkMuted,
        ),
      ),
    );
  }
}

/// The design system's switch: a 52 × 32 pill, `line` with an `ink` knob when off, `ink` with a `bg` knob when on.
class PulseSwitch extends StatelessWidget {
  const PulseSwitch({
    super.key,
    required this.value,
    required this.onChanged,
    this.label,
  });

  final bool value;

  /// Null disables it.
  final ValueChanged<bool>? onChanged;

  /// Read by screen readers.
  final String? label;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final motion = context.pulseMotion;
    final duration = motion.duration(PulseDurations.quick);
    final curve = motion.curve(PulseCurves.standard);
    return Semantics(
      container: true,
      toggled: value,
      enabled: onChanged != null,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onChanged == null ? null : () => onChanged!(!value),
        child: AnimatedContainer(
          duration: duration,
          curve: curve,
          width: 52,
          height: 32,
          padding: const EdgeInsets.all(3),
          decoration: BoxDecoration(
            color: value ? c.ink : c.line,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: AnimatedAlign(
            duration: duration,
            curve: curve,
            alignment: value ? Alignment.centerRight : Alignment.centerLeft,
            child: AnimatedContainer(
              duration: duration,
              curve: curve,
              width: 26,
              height: 26,
              decoration: BoxDecoration(
                color: value ? c.bg : c.ink,
                shape: BoxShape.circle,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A segmented control: options on `surface-2` (or [background]), the selected one filled in `ink`.
class PulseSegmented<T> extends StatelessWidget {
  const PulseSegmented({
    super.key,
    required this.options,
    required this.selected,
    required this.onSelected,
    this.height = 34,
    this.padding = 3,
    this.radius = 12,
    this.optionRadius,
    this.background,
  });

  /// Each option's value and label.
  final List<(T, String)> options;
  final T selected;
  final ValueChanged<T>? onSelected;
  final double height;
  final double padding;
  final double radius;

  /// The selected option's corners, 2 points inside [radius] by default.
  final double? optionRadius;
  final Color Function(PulseColors colors)? background;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final duration = context.pulseMotion.duration(PulseDurations.quick);
    return Container(
      padding: EdgeInsets.all(padding),
      decoration: BoxDecoration(
        color: background?.call(c) ?? c.surface2,
        borderRadius: BorderRadius.circular(radius),
      ),
      child: Row(
        children: [
          for (final (i, (value, label)) in options.indexed) ...[
            if (i > 0) const SizedBox(width: PulseSpacing.space1),
            Expanded(
              child: Semantics(
                button: true,
                selected: value == selected,
                label: label,
                excludeSemantics: true,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: onSelected == null ? null : () => onSelected!(value),
                  child: AnimatedContainer(
                    duration: duration,
                    height: height,
                    alignment: Alignment.center,
                    decoration: BoxDecoration(
                      color: value == selected ? c.ink : Colors.transparent,
                      borderRadius: BorderRadius.circular(
                        optionRadius ?? radius - 2,
                      ),
                    ),
                    child: Text(
                      label,
                      maxLines: 1,
                      style: PulseTextStyle.body.style.copyWith(
                        fontSize: 13,
                        height: 22 / 13,
                        fontWeight: FontWeight.w600,
                        fontVariations: const [FontVariation('wght', 600)],
                        color: value == selected ? c.onAccent : c.inkMuted,
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// A small text action in a row, such as Sign out or Revoke, in `state-low`.
class SettingsRowAction extends StatelessWidget {
  const SettingsRowAction({
    super.key,
    required this.label,
    required this.onTap,
    this.semanticLabel,
    this.padding = const EdgeInsets.fromLTRB(8, 10, 0, 10),
  });

  final String label;
  final VoidCallback? onTap;
  final String? semanticLabel;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    label: semanticLabel ?? label,
    excludeSemantics: true,
    child: GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: Padding(
        padding: padding,
        child: Text(label, style: SettingsText.action(context.pulseColors)),
      ),
    ),
  );
}

/// A banner: `lg` corners, 16 points of padding and a leading icon, 12 points before its content.
class SettingsBanner extends StatelessWidget {
  const SettingsBanner({
    super.key,
    required this.icon,
    required this.child,
    this.color,
    this.center = false,
  });

  final Widget icon;
  final Widget child;

  /// The fill, `surface-1` by default.
  final Color Function(PulseColors colors)? color;

  /// Centres the icon on the content; otherwise it sits a point below the top.
  final bool center;

  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    liveRegion: true,
    child: SettingsSurface(
      color: color,
      padding: const EdgeInsets.all(PulseSpacing.space4),
      child: Row(
        crossAxisAlignment: center
            ? CrossAxisAlignment.center
            : CrossAxisAlignment.start,
        children: [
          Padding(
            padding: EdgeInsets.only(top: center ? 0 : 1),
            child: SizedBox.square(dimension: 20, child: icon),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(child: child),
        ],
      ),
    ),
  );
}
