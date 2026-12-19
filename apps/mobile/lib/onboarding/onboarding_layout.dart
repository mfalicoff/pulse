import 'dart:math' as math;

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';
import '../widgets/pulse_icon.dart';

/// The page the server, sign-in and create-account screens share (the sign-in card): a back link, the title and its
/// lede, the content 24 points apart, and the actions at the foot of the screen. The content scrolls when the
/// keyboard or larger text needs the room, so the fields stay above the keyboard.
class OnboardingPage extends StatelessWidget {
  const OnboardingPage({
    super.key,
    required this.back,
    required this.onBack,
    required this.title,
    required this.lede,
    required this.children,
    required this.footer,
  });

  /// The back link's label: where it goes.
  final String back;
  final VoidCallback onBack;
  final String title;
  final String lede;

  /// The content between the lede and the footer.
  final List<Widget> children;

  /// The actions at the bottom of the screen.
  final Widget footer;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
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
                  // The card pulls the lede 8 points closer than the 24 between sections.
                  const SizedBox(height: PulseSpacing.space4),
                  Text(
                    lede,
                    style: PulseTextStyle.body.style.copyWith(
                      color: colors.inkMuted,
                    ),
                  ),
                  for (final child in children) ...[
                    const SizedBox(height: PulseSpacing.space6),
                    child,
                  ],
                  const SizedBox(height: PulseSpacing.space6),
                  const Spacer(),
                  const SizedBox(height: PulseSpacing.space6),
                  footer,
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

/// How the screens name a server: its address without the scheme, such as `pulse.example.net`.
String serverLabel(Uri server) {
  final port = server.hasPort ? ':${server.port}' : '';
  return '${server.host}$port${server.path}';
}
