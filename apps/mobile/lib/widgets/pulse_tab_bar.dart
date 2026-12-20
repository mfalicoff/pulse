import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import 'pulse_icon.dart';

/// The five tabs, in the tab bar's order.
enum PulseTab {
  today('Today', PulseIcon.today, '/'),
  train('Train', PulseIcon.train, '/train'),
  fuel('Fuel', PulseIcon.fuel, null),
  sleep('Sleep', PulseIcon.sleep, '/sleep'),
  trends('Trends', PulseIcon.trends, null);

  const PulseTab(this.label, this.icon, this.location);

  final String label;
  final PulseIcon icon;

  /// The tab's root route; null until its screen is built.
  final String? location;
}

/// The floating tab bar (the tab-bar card): 358 × 72 points of `surface-1` with 28-point corners and the sheet
/// shadow, five tabs, the current one on a `surface-3` pill.
class PulseTabBar extends StatelessWidget {
  const PulseTabBar({super.key, required this.current, this.onSelect});

  final PulseTab current;

  /// What a tap on a tab does; by default it goes to the tab's route.
  final ValueChanged<PulseTab>? onSelect;

  static const width = 358.0;
  static const height = 72.0;

  /// The room a screen leaves under its content for the bar: the bar and the 16 points under it.
  static const clearance = 120.0;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      container: true,
      label: 'Main',
      child: Container(
        width: width,
        height: height,
        padding: const EdgeInsets.fromLTRB(6, 8, 6, 10),
        decoration: BoxDecoration(
          color: colors.surface1,
          borderRadius: BorderRadius.circular(28),
          boxShadow: [context.pulseShadows.sheet],
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final tab in PulseTab.values)
              Expanded(
                child: _Tab(
                  tab: tab,
                  current: tab == current,
                  onTap: () => _select(context, tab),
                ),
              ),
          ],
        ),
      ),
    );
  }

  void _select(BuildContext context, PulseTab tab) {
    if (onSelect case final onSelect?) return onSelect(tab);
    final location = tab.location;
    if (tab == current || location == null) return;
    GoRouter.maybeOf(context)?.go(location);
  }
}

class _Tab extends StatelessWidget {
  const _Tab({required this.tab, required this.current, required this.onTap});

  final PulseTab tab;
  final bool current;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final ink = current ? colors.ink : colors.inkMuted;
    final weight = current ? 600 : 500;
    final motion = context.pulseMotion;
    return Semantics(
      button: true,
      selected: current,
      label: tab.label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.only(top: 2),
          child: Column(
            children: [
              AnimatedContainer(
                duration: motion.duration(PulseDurations.quick),
                curve: motion.curve(PulseCurves.standard),
                width: 52,
                height: 32,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: current
                      ? colors.surface3
                      : colors.surface3.withValues(alpha: 0),
                  borderRadius: BorderRadius.circular(PulseRadius.pill),
                ),
                child: PulseIconView(tab.icon, size: 22, color: ink),
              ),
              const SizedBox(height: 2),
              Text(
                tab.label,
                maxLines: 1,
                style: PulseTextStyle.label.style.copyWith(
                  fontSize: 11,
                  height: 14 / 11,
                  fontWeight: current ? FontWeight.w600 : FontWeight.w500,
                  fontVariations: [FontVariation('wght', weight.toDouble())],
                  color: ink,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
