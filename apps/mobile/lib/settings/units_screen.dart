import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../onboarding/onboarding_layout.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import 'preferences.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// The preview's invented sample: a 10.02 km run at 4:46 /km, 78.4 kg, 7 °C, on Monday 21 December at 18:40.
abstract final class UnitsPreview {
  static const _km = 10.02;
  static const _paceSecondsPerKm = 4 * 60 + 46;
  static const _kg = 78.4;
  static const _celsius = 7.0;
  static const _hour = 18, _minute = 40;

  /// `10.02 km at 4:46 /km · 78.4 kg · 7 °C` in [u].
  static String values(UnitSettings u) {
    final miles = u.distance == UnitPair.imperial;
    final distance = miles
        ? '${(_km / 1.609344).toStringAsFixed(2)} mi'
        : '${_km.toStringAsFixed(2)} km';
    final pace = miles
        ? _paceSecondsPerKm * 1.609344
        : _paceSecondsPerKm.toDouble();
    final secs = pace.round();
    final paceText =
        '${secs ~/ 60}:${(secs % 60).toString().padLeft(2, '0')} /${miles ? 'mi' : 'km'}';
    final weight = u.weight == UnitPair.imperial
        ? '${(_kg * 2.20462262).toStringAsFixed(1)} lb'
        : '${_kg.toStringAsFixed(1)} kg';
    final temperature = u.temperature == UnitPair.imperial
        ? '${(_celsius * 9 / 5 + 32).round()} °F'
        : '${_celsius.round()} °C';
    return '$distance at $paceText · $weight · $temperature';
  }

  /// `Monday 21 Dec · 18:40`, or `6:40 pm` on a 12-hour clock.
  static String date(UnitSettings u) {
    final time = u.clock12h
        ? '${_hour % 12 == 0 ? 12 : _hour % 12}:${_minute.toString().padLeft(2, '0')} ${_hour < 12 ? 'am' : 'pm'}'
        : '$_hour:${_minute.toString().padLeft(2, '0')}';
    return 'Monday 21 Dec · $time';
  }
}

/// Settings: units, on the phone's unit settings.
class UnitsRoute extends ConsumerStatefulWidget {
  const UnitsRoute({super.key});

  @override
  ConsumerState<UnitsRoute> createState() => _UnitsRouteState();
}

class _UnitsRouteState extends ConsumerState<UnitsRoute> {
  /// Custom chosen on its own: the rows stay as they are, and Custom stays selected while they match a system.
  bool _custom = false;

  @override
  Widget build(BuildContext context) {
    final units = ref.watch(unitSettingsProvider).value;
    if (units == null) return const Scaffold();
    final controller = ref.read(unitSettingsProvider.notifier);
    return UnitsScreen(
      units: units,
      selectedSystem: _custom ? UnitSystem.custom : units.system,
      onSystem: (system) {
        setState(() => _custom = system == UnitSystem.custom);
        switch (system) {
          case UnitSystem.metric:
            controller.set(UnitSettings.metric);
          case UnitSystem.imperial:
            controller.set(UnitSettings.imperial);
          case UnitSystem.custom:
            break;
        }
      },
      onChanged: (next) {
        setState(() => _custom = true);
        controller.set(next);
      },
    );
  }
}

/// Settings: units (the `settings-units` card).
class UnitsScreen extends StatelessWidget {
  const UnitsScreen({
    super.key,
    required this.units,
    this.selectedSystem,
    this.onSystem,
    this.onChanged,
  });

  final UnitSettings units;

  /// The selected system, by default the one [units] make up.
  final UnitSystem? selectedSystem;

  /// Metric or Imperial sets every row; Custom keeps them.
  final ValueChanged<UnitSystem>? onSystem;

  /// One row changed, which makes the units Custom.
  final ValueChanged<UnitSettings>? onChanged;

  UnitSystem get system => selectedSystem ?? units.system;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final u = units;
    Widget row(
      String title,
      String metric,
      String imperial,
      bool isImperial,
      UnitSettings Function(bool imperial) next,
    ) => SettingsRow(
      title: title,
      // The card's 168 is the control's content box; its 3-point padding adds to it.
      trailing: SizedBox(
        width: 174,
        child: _Segmented<bool>(
          options: [(false, metric), (true, imperial)],
          selected: isImperial,
          onSelected: onChanged == null ? null : (v) => onChanged!(next(v)),
        ),
      ),
    );
    UnitPair pair(bool imperial) =>
        imperial ? UnitPair.imperial : UnitPair.metric;

    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Units',
      children: [
        _Segmented<UnitSystem>(
          options: [for (final s in UnitSystem.values) (s, s.label)],
          selected: system,
          onSelected: onSystem,
          height: 36,
          padding: 4,
          radius: 14,
          surface: true,
        ),
        SettingsList(
          children: [
            row(
              'Distance',
              'km',
              'mi',
              u.distance == UnitPair.imperial,
              (v) => u.copyWith(distance: pair(v)),
            ),
            row(
              'Body weight',
              'kg',
              'lb',
              u.weight == UnitPair.imperial,
              (v) => u.copyWith(weight: pair(v)),
            ),
            row(
              'Temperature',
              '°C',
              '°F',
              u.temperature == UnitPair.imperial,
              (v) => u.copyWith(temperature: pair(v)),
            ),
            row(
              'Pool',
              'metres',
              'yards',
              u.pool == UnitPair.imperial,
              (v) => u.copyWith(pool: pair(v)),
            ),
            row(
              'Week starts',
              'Mon',
              'Sun',
              u.weekStartsSunday,
              (v) => u.copyWith(weekStartsSunday: v),
            ),
            row(
              'Clock',
              '24 h',
              '12 h',
              u.clock12h,
              (v) => u.copyWith(clock12h: v),
            ),
          ],
        ),
        SettingsCard(
          gap: 6,
          children: [
            const SettingsOverline('Looks like'),
            Text(UnitsPreview.values(u), style: SettingsText.numerals(c)),
            Text(
              UnitsPreview.date(u),
              style: SettingsText.numerals(
                c,
                size: 13,
                height: 18,
                color: c.inkMuted,
              ),
            ),
          ],
        ),
        const SettingsNote(
          'Units only change how values are shown. Pulse stores everything in metric, so switching never changes your history.',
        ),
      ],
    );
  }
}

/// The units card's segmented control: options 10-point rounded on `surface-2`, or for the system picker on
/// `surface-1` with the light theme's card border.
class _Segmented<T> extends StatelessWidget {
  const _Segmented({
    required this.options,
    required this.selected,
    required this.onSelected,
    this.height = 34,
    this.padding = 3,
    this.radius = 12,
    this.surface = false,
  });

  final List<(T, String)> options;
  final T selected;
  final ValueChanged<T>? onSelected;
  final double height;
  final double padding;
  final double radius;

  /// On `surface-1` instead of `surface-2`.
  final bool surface;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final light = Theme.of(context).brightness == Brightness.light;
    final duration = context.pulseMotion.duration(PulseDurations.quick);
    return Container(
      padding: EdgeInsets.all(padding),
      decoration: BoxDecoration(
        color: surface ? c.surface1 : c.surface2,
        borderRadius: BorderRadius.circular(radius),
      ),
      foregroundDecoration: surface && light
          ? BoxDecoration(
              borderRadius: BorderRadius.circular(radius),
              border: Border.all(color: c.line),
            )
          : null,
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
                      borderRadius: BorderRadius.circular(10),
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
