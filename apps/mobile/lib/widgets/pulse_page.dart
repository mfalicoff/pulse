import 'dart:math' as math;

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';
import 'pulse_icon.dart';

/// The page the cards' pushed screens share: a back link, the title and an optional lede, the content 24 points
/// apart, and optional actions at the foot of the screen. The whole page scrolls when its content needs the room
/// (the keyboard, larger text, a long list).
class PulsePage extends StatelessWidget {
  const PulsePage({
    super.key,
    required this.back,
    required this.onBack,
    required this.title,
    this.lede,
    required this.children,
    this.footer,
    this.action,
  });

  /// The back link's label: where it goes.
  final String back;
  final VoidCallback onBack;
  final String title;
  final String? lede;

  /// The content under the title (and the lede).
  final List<Widget> children;

  /// The actions at the bottom of the screen, under a spacer that takes the room the content leaves.
  final Widget? footer;

  /// An action at the right of the back link, such as "Mark all read".
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final lede = this.lede;
    final footer = this.footer;
    return Scaffold(
      body: CustomScrollView(
        slivers: [
          SliverFillRemaining(
            hasScrollBody: false,
            // The padding sits inside: SliverFillRemaining doesn't leave room for a SliverPadding's bottom.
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
                  if (action case final action?)
                    Row(
                      children: [
                        Expanded(
                          child: BackLink(label: back, onTap: onBack),
                        ),
                        action,
                      ],
                    )
                  else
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
                  if (lede != null) ...[
                    // The cards pull the lede 8 points closer than the 24 between sections.
                    const SizedBox(height: PulseSpacing.space4),
                    Text(
                      lede,
                      style: PulseTextStyle.body.style.copyWith(
                        color: colors.inkMuted,
                      ),
                    ),
                  ],
                  for (final child in children) ...[
                    const SizedBox(height: PulseSpacing.space6),
                    child,
                  ],
                  if (footer != null) ...[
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

/// "‹ Server": a 44-point back link in `ink-muted`.
class BackLink extends StatelessWidget {
  const BackLink({super.key, required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final muted = context.pulseColors.inkMuted;
    return Align(
      alignment: Alignment.centerLeft,
      child: Semantics(
        button: true,
        label: 'Back to $label',
        excludeSemantics: true,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: SizedBox(
            height: 44,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                // The design system has a right chevron only; the back chevron is its mirror image.
                Transform.flip(
                  flipX: true,
                  child: PulseIconView(
                    PulseIcon.chevronRight,
                    size: 20,
                    color: muted,
                  ),
                ),
                const SizedBox(width: 2),
                Text(
                  label,
                  style: PulseTextStyle.body.style.copyWith(
                    fontWeight: FontWeight.w500,
                    fontVariations: const [FontVariation('wght', 500)],
                    color: muted,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Goes back to the previous screen, or to [fallback] when the app opened on this one.
void goBack(BuildContext context, String fallback) {
  final router = GoRouter.maybeOf(context);
  if (router == null) {
    Navigator.maybePop(context);
  } else if (router.canPop()) {
    router.pop();
  } else {
    router.go(fallback);
  }
}
