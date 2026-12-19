/// The controls the routines screens share: setting rows, the − and + stepper, the switch, the sets × reps badge
/// and the icons the cards draw that aren't in the design system's set.
library;

import 'package:material_ui/material_ui.dart';

import '../theme/pulse_theme.dart';
import '../widgets/pulse_list.dart';

/// "A", "A and B", "A, B and C".
String joinWords(List<String> items) => switch (items) {
  [] => '',
  [final only] => only,
  _ => '${items.sublist(0, items.length - 1).join(', ')} and ${items.last}',
};

/// A setting inside a card: its title over a 13-point line of help, and its control at the right.
class SettingRow extends StatelessWidget {
  const SettingRow({
    super.key,
    required this.title,
    required this.subtitle,
    required this.trailing,
  });

  final String title;
  final String subtitle;
  final Widget trailing;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Expanded(
        child: PulseRowText(title: title, lines: [(subtitle, null)]),
      ),
      const SizedBox(width: PulseSpacing.space3),
      trailing,
    ],
  );
}

/// A number between a − and a + button: 40-point `surface-2` buttons 10 points from a 20-point Space Grotesk value
/// and its 13-point unit.
class PulseStepper extends StatelessWidget {
  const PulseStepper({
    super.key,
    required this.value,
    required this.label,
    this.unit = '',
    required this.onMinus,
    required this.onPlus,
  });

  final String value;
  final String unit;

  /// What a screen reader calls the value.
  final String label;
  final VoidCallback? onMinus;
  final VoidCallback? onPlus;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final number = PulseTextStyle.metric.style.copyWith(
      fontSize: 20,
      height: 22 / 20,
      letterSpacing: 0,
      color: colors.ink,
    );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        _StepButton(sign: '−', label: 'Less', onTap: onMinus),
        const SizedBox(width: 10),
        Semantics(
          label: label,
          value: '$value$unit',
          excludeSemantics: true,
          child: ConstrainedBox(
            constraints: const BoxConstraints(minWidth: 54),
            child: Text.rich(
              TextSpan(
                text: value,
                children: [
                  if (unit.isNotEmpty)
                    TextSpan(
                      text: unit,
                      style: number.copyWith(
                        fontSize: 13,
                        fontWeight: FontWeight.w500,
                        fontVariations: const [FontVariation('wght', 500)],
                        color: colors.inkMuted,
                      ),
                    ),
                ],
              ),
              style: number,
              textAlign: TextAlign.center,
            ),
          ),
        ),
        const SizedBox(width: 10),
        _StepButton(sign: '+', label: 'More', onTap: onPlus),
      ],
    );
  }
}

class _StepButton extends StatelessWidget {
  const _StepButton({required this.sign, required this.label, this.onTap});

  final String sign;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      enabled: onTap != null,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          width: 40,
          height: 40,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(12),
          ),
          child: Text(
            sign,
            style: PulseTextStyle.body.style.copyWith(
              fontSize: 22,
              height: 22 / 22,
              fontWeight: FontWeight.w600,
              fontVariations: const [FontVariation('wght', 600)],
              color: onTap == null ? colors.inkFaint : colors.ink,
            ),
          ),
        ),
      ),
    );
  }
}

/// The design system's switch: a 52 × 32 pill with a 26-point knob, `ink` when on and `surface-3` when off.
class PulseSwitch extends StatelessWidget {
  const PulseSwitch({
    super.key,
    required this.value,
    required this.label,
    required this.onChanged,
  });

  final bool value;
  final String label;
  final ValueChanged<bool>? onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      toggled: value,
      label: label,
      enabled: onChanged != null,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onChanged == null ? null : () => onChanged!(!value),
        child: Container(
          width: 52,
          height: 32,
          padding: const EdgeInsets.all(3),
          alignment: value ? Alignment.centerRight : Alignment.centerLeft,
          decoration: BoxDecoration(
            color: value ? colors.ink : colors.surface3,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: Container(
            width: 26,
            height: 26,
            decoration: BoxDecoration(
              color: value ? colors.bg : colors.ink,
              shape: BoxShape.circle,
            ),
          ),
        ),
      ),
    );
  }
}

/// An exercise's template sets and reps, "4 × 6": 15-point Space Grotesk on a `surface-2` chip.
class SetsBadge extends StatelessWidget {
  const SetsBadge(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 10),
      decoration: BoxDecoration(
        color: colors.surface2,
        borderRadius: BorderRadius.circular(10),
      ),
      child: Text(
        text,
        style: PulseTextStyle.metric.style.copyWith(
          fontSize: 15,
          height: 22 / 15,
          letterSpacing: 0,
          color: colors.ink,
        ),
      ),
    );
  }
}

/// The drag handle the routine-edit card draws: two 14-point lines, on the icons' 24-point grid.
class DragHandlePainter extends CustomPainter {
  const DragHandlePainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final s = size.width / 24;
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.75 * s
      ..strokeCap = StrokeCap.round;
    canvas
      ..drawLine(Offset(5 * s, 9 * s), Offset(19 * s, 9 * s), paint)
      ..drawLine(Offset(5 * s, 15 * s), Offset(19 * s, 15 * s), paint);
  }

  @override
  bool shouldRepaint(DragHandlePainter old) => old.color != color;
}

/// The remove cross the exercise-muscles card draws, on the icons' 24-point grid with a 2-point stroke.
class CrossPainter extends CustomPainter {
  const CrossPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final s = size.width / 24;
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2 * s
      ..strokeCap = StrokeCap.round;
    canvas
      ..drawLine(Offset(6 * s, 6 * s), Offset(18 * s, 18 * s), paint)
      ..drawLine(Offset(18 * s, 6 * s), Offset(6 * s, 18 * s), paint);
  }

  @override
  bool shouldRepaint(CrossPainter old) => old.color != color;
}

/// A dialog action for [AlertDialog.adaptive]: `state-low` when it destroys something.
Widget adaptiveAction(
  BuildContext context, {
  required String label,
  required VoidCallback onPressed,
  bool destructive = false,
}) {
  final colors = context.pulseColors;
  return TextButton(
    onPressed: onPressed,
    style: TextButton.styleFrom(
      foregroundColor: destructive ? colors.stateLow : colors.ink,
    ),
    child: Text(label),
  );
}
