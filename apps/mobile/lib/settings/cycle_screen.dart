import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../onboarding/onboarding_layout.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// The cycle's phases, in order, as the phase bar labels them.
enum CyclePhase {
  period('Period'),
  follicular('Follicular'),
  ovulation('Ovulation'),
  luteal('Luteal');

  const CyclePhase(this.label);

  final String label;
}

/// Where period dates come from.
enum PeriodSource { phone, checkIn }

/// This cycle, as the server estimates it.
@immutable
class CycleEstimate {
  const CycleEstimate({
    required this.day,
    required this.phase,
    required this.estimated,
    required this.summary,
    required this.phaseDays,
  });

  /// The day of the cycle, from 1.
  final int day;
  final CyclePhase phase;

  /// Whether the phase is estimated rather than known.
  final bool estimated;

  /// The next period and the learned cycle length, in a sentence.
  final String summary;

  /// How many days each phase takes, in [CyclePhase] order: the bar's proportions.
  final List<int> phaseDays;
}

/// What the cycle tracking screen shows.
@immutable
class CycleSettings {
  const CycleSettings({
    this.on = false,
    this.estimate,
    this.source = PeriodSource.phone,
    this.symptoms = true,
    this.baselineCycles,
  });

  final bool on;

  /// This cycle, once there is one to show.
  final CycleEstimate? estimate;
  final PeriodSource source;

  /// Whether the check-in asks about symptoms.
  final bool symptoms;

  /// How many cycles the phase baselines are learned from, once they are on.
  final int? baselineCycles;
}

/// Cycle tracking (the `settings-cycle` card). Its data lives on the server, which doesn't store it yet, so the
/// screen shows the setting off.
class CycleRoute extends ConsumerWidget {
  const CycleRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) => CycleScreen(
    settings: const CycleSettings(),
    // TODO(cycle data API): the opt-in setting, the estimate, the source and deleting the data are the cycle data
    // issue's endpoints (not built yet). Read and write them here once they are in contracts/openapi.yaml; until
    // then the switch stays off and does nothing.
    onToggle: null,
  );
}

/// The cycle tracking screen, for [settings].
class CycleScreen extends StatelessWidget {
  const CycleScreen({
    super.key,
    required this.settings,
    this.onToggle,
    this.onSource,
    this.onSymptoms,
    this.onDelete,
  });

  final CycleSettings settings;
  final ValueChanged<bool>? onToggle;
  final ValueChanged<PeriodSource>? onSource;
  final ValueChanged<bool>? onSymptoms;

  /// Deletes every cycle record, after the system dialog confirms it.
  final VoidCallback? onDelete;

  static const _why = [
    'Pulse estimates your phase from period dates and learns your cycle length.',
    "After 3 cycles, each morning is compared with the same phase in earlier cycles, so an expected change isn't "
        'scored as poor recovery.',
    "It doesn't change your training: it shows the phase next to recovery.",
    "Stored encrypted. Never in logs or notifications, never seen by the server's admin, and deletable on its own.",
  ];

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final s = settings;
    final estimate = s.estimate;
    final text = PulseTextStyle.body.style.copyWith(
      fontSize: 14,
      height: 20 / 14,
      color: c.ink,
    );
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Cycle tracking',
      children: [
        SettingsList(
          children: [
            SettingsRow(
              title: 'Track my cycle',
              titleSize: 17,
              subtitle: 'Off unless you turn it on',
              verticalPadding: 16,
              trailing: PulseSwitch(
                value: s.on,
                onChanged: onToggle,
                label: 'Track my cycle',
              ),
            ),
          ],
        ),
        SettingsCard(
          gap: 10,
          children: [
            for (final line in _why)
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(top: 1),
                    child: PulseIconView(
                      PulseIcon.check,
                      size: 18,
                      color: c.inkMuted,
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(child: Text(line, style: text)),
                ],
              ),
          ],
        ),
        if (s.on) ...[
          if (estimate != null)
            SettingsSection(title: 'This cycle', child: _ThisCycle(estimate)),
          SettingsSection(
            title: 'Source',
            child: SettingsList(
              children: [
                SettingsRow(
                  title: 'Period dates',
                  subtitle:
                      "From the phone's health app, or logged in the check-in",
                  // The card's 140 points are the control's content box; its 3-point padding adds to them.
                  trailing: SizedBox(
                    width: 146,
                    child: PulseSegmented(
                      options: const [
                        (PeriodSource.phone, 'Phone'),
                        (PeriodSource.checkIn, 'Check-in'),
                      ],
                      selected: s.source,
                      onSelected: onSource,
                    ),
                  ),
                ),
                SettingsRow(
                  title: 'Symptoms in the check-in',
                  subtitle: 'Flow, cramps, mood and more',
                  trailing: PulseSwitch(
                    value: s.symptoms,
                    onChanged: onSymptoms,
                    label: 'Symptoms in the check-in',
                  ),
                ),
                SettingsRow(
                  title: 'Phase baselines',
                  subtitle:
                      'Recovery compares each morning with the same phase',
                  value: s.baselineCycles == null
                      ? 'Off'
                      : 'On · ${s.baselineCycles} cycles',
                  valueColor: (c) => c.ink,
                ),
              ],
            ),
          ),
          PulseButton(
            label: 'Delete all cycle data',
            kind: PulseButtonKind.ghost,
            color: (c) => c.stateLow,
            onPressed: onDelete == null ? null : () => _confirmDelete(context),
          ),
        ],
      ],
    );
  }

  Future<void> _confirmDelete(BuildContext context) async {
    final confirmed = await showAdaptiveDialog<bool>(
      context: context,
      builder: (context) => AlertDialog.adaptive(
        title: const Text('Delete all cycle data?'),
        content: const Text(
          "Every period date, symptom and phase baseline is deleted. This can't be undone.",
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Delete'),
          ),
        ],
      ),
    );
    if (confirmed == true) onDelete?.call();
  }
}

class _ThisCycle extends StatelessWidget {
  const _ThisCycle(this.estimate);

  final CycleEstimate estimate;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final e = estimate;
    final label = PulseTextStyle.body.style.copyWith(
      fontSize: 11,
      height: 22 / 11,
      color: c.inkMuted,
    );
    return SettingsCard(
      gap: 6,
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            // 35 rather than the card's 34: the browser rounds the font's ascent and descent to whole pixels, which
            // makes this baseline-aligned row a point taller than Flutter's fractional metrics do. At 34 the badge and
            // everything below sat a point higher than the card.
            Text(
              'Day ${e.day}',
              style: SettingsText.numerals(
                c,
                size: 28,
                height: 35,
                weight: FontWeight.w600,
              ),
            ),
            if (e.estimated) const SettingsBadge('Estimated'),
          ],
        ),
        Text('${e.phase.label} phase', style: SettingsText.title(c)),
        Text(e.summary, style: SettingsText.sub(c)),
        Padding(
          padding: const EdgeInsets.only(top: 8),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(PulseRadius.pill),
            child: SizedBox(
              height: 10,
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final phase in CyclePhase.values) ...[
                    if (phase.index > 0) const SizedBox(width: 2),
                    Expanded(
                      flex: e.phaseDays[phase.index],
                      child: ColoredBox(
                        color: phase == e.phase ? c.inkMuted : c.line,
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            for (final phase in CyclePhase.values)
              Text(
                phase.label,
                style: phase == e.phase
                    ? label.copyWith(
                        color: c.ink,
                        fontWeight: FontWeight.w600,
                        fontVariations: const [FontVariation('wght', 600)],
                      )
                    : label,
              ),
          ],
        ),
      ],
    );
  }
}
