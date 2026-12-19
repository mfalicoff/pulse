/// The design system's buttons, text fields and banners, as the design cards draw them.
library;

import 'package:material_ui/material_ui.dart';

import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import 'pulse_icon.dart';

/// The button styles of the design system.
enum PulseButtonKind {
  /// Filled in `ink`, with `on-accent` text: the one main action of a screen.
  primary,

  /// No fill, `ink` text: a secondary action under the primary one.
  ghost,

  /// Filled in `surface-2`, with `ink` text: an action that isn't the screen's main one, such as "Add a routine".
  secondary,

  /// Filled in `state-low`, with `on-accent` text: an action that destroys something.
  danger,
}

/// A full-width 48-point button with `md` corners and a 15-point semibold label.
class PulseButton extends StatelessWidget {
  const PulseButton({
    super.key,
    required this.label,
    required this.onPressed,
    this.kind = PulseButtonKind.primary,
    this.busy = false,
    this.color,
    this.icon,
    this.height = PulseButton.defaultHeight,
    this.expand = true,
  });

  final String label;

  /// The label's colour in place of the kind's, such as `state-low` for a sign-out on `surface-2`.
  final Color Function(PulseColors colors)? color;

  /// A 20-point icon before the label, 8 points from it.
  final PulseIcon? icon;

  /// 48 points by default.
  final double height;

  /// Whether the button takes the full width, or only its label's and 20 points each side.
  final bool expand;

  /// Null disables the button.
  final VoidCallback? onPressed;
  final PulseButtonKind kind;

  /// Shows a small spinner instead of the label while the action runs; taps are ignored meanwhile.
  final bool busy;

  static const defaultHeight = 48.0;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final fill = switch (kind) {
      PulseButtonKind.primary => colors.ink,
      PulseButtonKind.ghost => Colors.transparent,
      PulseButtonKind.secondary => colors.surface2,
      PulseButtonKind.danger => colors.stateLow,
    };
    final ink =
        color?.call(colors) ??
        switch (kind) {
          PulseButtonKind.primary || PulseButtonKind.danger => colors.onAccent,
          PulseButtonKind.ghost || PulseButtonKind.secondary => colors.ink,
        };
    final enabled = onPressed != null && !busy;
    final style = PulseTextStyle.body.style.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: ink,
    );
    return Semantics(
      button: true,
      enabled: enabled,
      label: label,
      excludeSemantics: true,
      child: Material(
        color: fill,
        borderRadius: BorderRadius.circular(PulseRadius.md),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: enabled ? onPressed : null,
          splashColor: ink.withValues(alpha: 0.12),
          highlightColor: ink.withValues(alpha: 0.08),
          child: Container(
            height: height,
            width: expand ? double.infinity : null,
            padding: expand
                ? null
                : const EdgeInsets.symmetric(horizontal: PulseSpacing.space5),
            child: Center(
              widthFactor: expand ? null : 1,
              child: busy
                  ? SizedBox.square(
                      dimension: PulseSpacing.space5,
                      child: CircularProgressIndicator(
                        strokeWidth: 2,
                        color: ink,
                      ),
                    )
                  : icon == null
                  ? Text(label, style: style, textAlign: TextAlign.center)
                  : Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        PulseIconView(icon!, size: 20, color: ink),
                        const SizedBox(width: PulseSpacing.space2),
                        // A long label wraps in a full-width button; one that hugs its label has no width to wrap in.
                        if (expand)
                          Flexible(child: Text(label, style: style))
                        else
                          Text(label, style: style),
                      ],
                    ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A labelled text field: a 13-point label over a 52-point `surface-2` well with `md` corners and a 2-point border,
/// `focus` while it has focus and `state-low` while [error] is set, with an optional message or note under it.
class PulseTextField extends StatefulWidget {
  const PulseTextField({
    super.key,
    required this.label,
    required this.controller,
    this.focusNode,
    this.error = false,
    this.message,
    this.note,
    this.obscure = false,
    this.keyboardType,
    this.textInputAction,
    this.autofillHints,
    this.textCapitalization = TextCapitalization.none,
    this.numerals = false,
    this.autofocus = false,
    this.onSubmitted,
    this.onChanged,
    this.fill,
    this.trailing,
    this.textStyle,
  });

  final String label;
  final TextEditingController controller;
  final FocusNode? focusNode;

  /// Marks the field: a `state-low` border.
  final bool error;

  /// Shown under the field in `state-low`, in place of [note].
  final String? message;

  /// Help shown under the field in `ink-muted`.
  final String? note;

  /// A password: dots, with a Show button that reveals it.
  final bool obscure;
  final TextInputType? keyboardType;
  final TextInputAction? textInputAction;
  final Iterable<String>? autofillHints;
  final TextCapitalization textCapitalization;

  /// Space Grotesk with tabular figures and wide tracking, for codes.
  final bool numerals;
  final bool autofocus;
  final ValueChanged<String>? onSubmitted;
  final ValueChanged<String>? onChanged;

  /// The well's fill in place of `surface-2`, such as `bg` on a sheet.
  final Color Function(PulseColors colors)? fill;

  /// An action at the end of the well, such as Paste.
  final Widget? trailing;

  /// The text's style in place of the field's own (its colour stays `ink`).
  final TextStyle? textStyle;

  static const height = 52.0;

  @override
  State<PulseTextField> createState() => _PulseTextFieldState();
}

class _PulseTextFieldState extends State<PulseTextField> {
  FocusNode? _ownFocus;
  bool _revealed = false;

  FocusNode get _focus => widget.focusNode ?? (_ownFocus ??= FocusNode());

  @override
  void initState() {
    super.initState();
    _focus.addListener(_changed);
    // A prefilled field opens with the caret after its text. Left unset, focusing it picks a selection itself, and
    // Android then shows a selection handle nobody asked for.
    final controller = widget.controller;
    if (controller.text.isNotEmpty && !controller.selection.isValid) {
      controller.selection = TextSelection.collapsed(
        offset: controller.text.length,
      );
    }
  }

  @override
  void didUpdateWidget(PulseTextField old) {
    super.didUpdateWidget(old);
    if (old.focusNode != widget.focusNode) {
      (old.focusNode ?? _ownFocus)?.removeListener(_changed);
      _focus.addListener(_changed);
    }
  }

  @override
  void dispose() {
    _focus.removeListener(_changed);
    _ownFocus?.dispose();
    super.dispose();
  }

  void _changed() => setState(() {});

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final border = widget.error
        ? colors.stateLow
        : _focus.hasFocus
        ? colors.focus
        : Colors.transparent;
    final hidden = widget.obscure && !_revealed;
    var text = PulseTextStyle.body.style.copyWith(
      fontSize: 16,
      height: 22 / 16,
      color: colors.ink,
    );
    if (widget.numerals) {
      text = PulseTextStyle.metric.style.copyWith(
        fontSize: 16,
        height: 22 / 16,
        fontWeight: FontWeight.w600,
        fontVariations: const [FontVariation('wght', 600)],
        letterSpacing: 16 * 0.08,
        color: colors.ink,
      );
    } else if (hidden) {
      text = text.copyWith(letterSpacing: 16 * 0.2);
    }
    if (widget.textStyle case final style?) {
      text = style.copyWith(color: colors.ink);
    }
    final small = PulseTextStyle.label.style;
    final label = small.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: colors.inkMuted,
    );
    final under = widget.message ?? widget.note;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(widget.label, style: label),
        const SizedBox(height: 6),
        AnimatedContainer(
          duration: context.pulseMotion.duration(PulseDurations.instant),
          height: PulseTextField.height,
          // The 2-point border sits inside the box and adds to this, as `box-sizing: border-box` does in the card.
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: widget.fill?.call(colors) ?? colors.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
            border: Border.all(color: border, width: 2),
          ),
          child: Row(
            children: [
              Expanded(
                child: TextField(
                  controller: widget.controller,
                  focusNode: _focus,
                  autofocus: widget.autofocus,
                  obscureText: hidden,
                  obscuringCharacter: '•',
                  enableSuggestions: !widget.obscure,
                  autocorrect: false,
                  keyboardType: widget.keyboardType,
                  textInputAction: widget.textInputAction,
                  autofillHints: widget.autofillHints,
                  textCapitalization: widget.textCapitalization,
                  onSubmitted: widget.onSubmitted,
                  onChanged: widget.onChanged,
                  style: text,
                  cursorColor: colors.ink,
                  cursorHeight: 20,
                  textAlignVertical: TextAlignVertical.center,
                  decoration: const InputDecoration.collapsed(hintText: null),
                ),
              ),
              if (widget.trailing case final trailing?) ...[
                const SizedBox(width: PulseSpacing.space2),
                trailing,
              ],
              if (widget.obscure)
                Semantics(
                  button: true,
                  label: _revealed ? 'Hide password' : 'Show password',
                  excludeSemantics: true,
                  child: GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => setState(() => _revealed = !_revealed),
                    child: Padding(
                      padding: const EdgeInsets.only(left: PulseSpacing.space2),
                      child: Text(
                        _revealed ? 'Hide' : 'Show',
                        style: PulseTextStyle.body.style.copyWith(
                          fontSize: 14,
                          height: 20 / 14,
                          fontWeight: FontWeight.w600,
                          fontVariations: const [FontVariation('wght', 600)],
                          color: colors.inkMuted,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
        if (under != null) ...[
          const SizedBox(height: 6),
          Semantics(
            liveRegion: widget.message != null,
            child: Text(
              under,
              style: small.copyWith(
                fontWeight: FontWeight.w400,
                fontVariations: const [FontVariation('wght', 400)],
                color: widget.message != null
                    ? colors.stateLow
                    : colors.inkMuted,
              ),
            ),
          ),
        ],
      ],
    );
  }
}

/// A banner card: `lg` corners, 16 points of padding, a leading icon and a title over a line of help.
class PulseBanner extends StatelessWidget {
  const PulseBanner({
    super.key,
    required this.title,
    required this.message,
    required this.leading,
    this.color,
    this.gap = 2,
  });

  /// An error banner: `muscle-soft` with the alert icon in `state-low`.
  factory PulseBanner.error({
    Key? key,
    required String title,
    required String message,
  }) => PulseBanner(
    key: key,
    title: title,
    message: message,
    leading: const _BannerAlert(),
    color: (c) => c.muscleSoft,
  );

  /// A banner on `surface-1` with [icon] in a 40-point `surface-2` tile.
  factory PulseBanner.info({
    Key? key,
    required String title,
    required String message,
    required PulseIcon icon,
    double gap = 2,
  }) => PulseBanner(
    key: key,
    title: title,
    message: message,
    leading: PulseIconTile(icon),
    gap: gap,
  );

  final String title;
  final String message;
  final Widget leading;

  /// The banner's fill; `surface-1` by default.
  final Color Function(PulseColors colors)? color;

  /// Between the title and the message.
  final double gap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final fill = color?.call(colors) ?? colors.surface1;
    final light = Theme.of(context).brightness == Brightness.light;
    final t = PulseTextStyle.body.style.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: colors.ink,
    );
    final sub = PulseTextStyle.label.style.copyWith(
      fontWeight: FontWeight.w400,
      fontVariations: const [FontVariation('wght', 400)],
      color: colors.inkMuted,
    );
    return Semantics(
      container: true,
      liveRegion: true,
      child: Container(
        padding: const EdgeInsets.all(PulseSpacing.space4),
        decoration: BoxDecoration(
          color: fill,
          borderRadius: BorderRadius.circular(PulseRadius.lg),
        ),
        // Cards are flat: a 1px line border in the light theme, none in the dark, drawn over the card so nothing
        // moves.
        foregroundDecoration: light && fill == colors.surface1
            ? BoxDecoration(
                borderRadius: BorderRadius.circular(PulseRadius.lg),
                border: Border.all(color: colors.line),
              )
            : null,
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            leading,
            const SizedBox(width: PulseSpacing.space3),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(title, style: t),
                  SizedBox(height: gap),
                  Text(message, style: sub),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A 40-point `surface-2` tile with `ink` [icon] at 20 points.
class PulseIconTile extends StatelessWidget {
  const PulseIconTile(this.icon, {super.key});

  final PulseIcon icon;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Container(
      width: 40,
      height: 40,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: colors.surface2,
        borderRadius: BorderRadius.circular(12),
      ),
      child: PulseIconView(icon, size: 20, color: colors.ink),
    );
  }
}

class _BannerAlert extends StatelessWidget {
  const _BannerAlert();

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 1),
    child: PulseIconView(
      PulseIcon.alert,
      size: 20,
      color: context.pulseColors.stateLow,
    ),
  );
}
