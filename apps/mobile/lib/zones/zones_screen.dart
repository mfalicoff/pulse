import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart' as api;
import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../settings/preferences.dart';
import '../settings/routes.dart';
import '../settings/settings_ui.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'zones_data.dart';

/// Settings: Training zones, on the account's zones.
class ZonesRoute extends ConsumerStatefulWidget {
  const ZonesRoute({super.key});

  @override
  ConsumerState<ZonesRoute> createState() => _ZonesRouteState();
}

class _ZonesRouteState extends ConsumerState<ZonesRoute> {
  var _tab = ZoneTab.heartRate;
  var _sport = ZoneSport.running;
  ZoneField? _editing;
  bool _failed = false;

  /// Runs [change], and says so when the server refuses it or can't be reached.
  Future<void> _run(Future<void> Function(ZonesController c) change) async {
    setState(() => _failed = false);
    try {
      await change(ref.read(zonesProvider.notifier));
    } on Exception {
      if (mounted) setState(() => _failed = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final zones = ref.watch(zonesProvider);
    final units = PaceUnits.of(
      ref.watch(unitSettingsProvider).value ?? UnitSettings.metric,
    );
    final data = zones.value;
    if (data == null) {
      if (!zones.hasError) return const Scaffold();
      return ZonesUnavailable(onRetry: () => ref.invalidate(zonesProvider));
    }
    final kind = kindFor(_tab, _sport);
    final k = data.kinds.where((k) => k.kind == kind).firstOrNull;
    if (k == null) {
      return ZonesUnavailable(onRetry: () => ref.invalidate(zonesProvider));
    }
    final today = ref.read(clockProvider)();
    return ZonesScreen(
      tab: _tab,
      sport: _sport,
      view: kindView(
        k,
        data.suggestions,
        units,
        today,
        estimates: data.estimates,
      ),
      updateFromGarmin: data.updateFromGarmin,
      editing: _editing,
      failed: _failed,
      onTab: (t) => setState(() {
        _tab = t;
        _editing = null;
      }),
      onSport: (s) => setState(() {
        _sport = s;
        _editing = null;
      }),
      onMethod: (m) => _run((c) => c.setMethod(kind, m)),
      onEdit: (field) => setState(() => _editing = field),
      onCancelEdit: () => setState(() => _editing = null),
      onSave: (row, value, origin) async {
        final field = row.field;
        if (field == null) return;
        // Paces are typed in the unit shown and stored per km or per 100 m.
        final stored = switch (field) {
          ThresholdField(name: api.ThresholdName.thresholdPaceSPerKm) =>
            units.runToKm(value),
          ThresholdField(name: api.ThresholdName.cssSPer100m) =>
            units.swimTo100m(value),
          _ => value,
        };
        setState(() => _editing = null);
        await _run((c) => c.setField(kind, field, stored, origin: origin));
      },
      onAccept: (id) => _run((c) => c.accept(id)),
      onDismiss: (id) => _run((c) => c.dismiss(id)),
      onUpdateFromGarmin: (on) => _run((c) => c.setUpdateFromGarmin(on)),
    );
  }
}

/// Training zones when they couldn't be read.
class ZonesUnavailable extends StatelessWidget {
  const ZonesUnavailable({super.key, required this.onRetry});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => SettingsPage(
    back: 'Settings',
    onBack: () => goBack(context, SettingsRoutes.settings),
    title: 'Training zones',
    children: [
      const SettingsNote(
        "Couldn't read your zones from the server. Check the connection and try again.",
      ),
      PulseButton(
        label: 'Try again',
        kind: PulseButtonKind.secondary,
        onPressed: onRetry,
      ),
    ],
  );
}

/// The zone colours, zone 1 to 7.
Color zoneColor(PulseColors c, int number) => switch (number) {
  1 => c.inkFaint,
  2 => c.stateHigh,
  3 => c.fuel,
  4 => c.strain,
  5 => c.stateLow,
  6 => c.muscle,
  _ => c.fat,
};

/// Training zones (the `zones` card): per sport, the method and thresholds, the zones they give, a suggested
/// threshold to use or keep, and whether Garmin's detections are suggested.
class ZonesScreen extends StatelessWidget {
  const ZonesScreen({
    super.key,
    required this.tab,
    this.sport = ZoneSport.running,
    required this.view,
    required this.updateFromGarmin,
    this.editing,
    this.failed = false,
    this.onTab,
    this.onSport,
    this.onMethod,
    this.onEdit,
    this.onCancelEdit,
    this.onSave,
    this.onAccept,
    this.onDismiss,
    this.onUpdateFromGarmin,
  });

  final ZoneTab tab;
  final ZoneSport sport;

  /// The kind the tab (and, for heart rate, the sport) shows.
  final KindView view;
  final bool updateFromGarmin;

  /// The threshold being typed in, if any.
  final ZoneField? editing;

  /// The last change didn't reach the server.
  final bool failed;
  final ValueChanged<ZoneTab>? onTab;
  final ValueChanged<ZoneSport>? onSport;
  final ValueChanged<api.ZoneMethod>? onMethod;
  final ValueChanged<ZoneField>? onEdit;
  final VoidCallback? onCancelEdit;
  final void Function(ThresholdRow row, int value, ThresholdOrigin? origin)?
  onSave;
  final ValueChanged<String>? onAccept;
  final ValueChanged<String>? onDismiss;
  final ValueChanged<bool>? onUpdateFromGarmin;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final heartRate = tab == ZoneTab.heartRate;
    Widget gap16(List<Widget> children) => Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, child) in children.indexed) ...[
          if (i > 0) const SizedBox(height: PulseSpacing.space4),
          child,
        ],
      ],
    );
    final suggestion = view.suggestion;
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Training zones',
      lede: 'Zones drive the colours, time-in-zone, strain and the suggestions. Set them from your own thresholds.',
      ledeSize: 14,
      ledeGap: PulseSpacing.space2,
      children: [
        _Segments<ZoneTab>(
          label: 'Zone type',
          options: [for (final t in ZoneTab.values) (t, t.label)],
          selected: tab,
          onSelected: onTab,
        ),
        if (failed)
          Text(
            "Couldn't save that. Check the connection and try again.",
            style: _ZoneText.small(c, size: 13, color: c.stateLow),
          ),
        gap16([
          if (heartRate) ...[
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _Segments<ZoneSport>(
                  label: 'Sport',
                  options: [for (final s in ZoneSport.values) (s, s.label)],
                  selected: sport,
                  onSelected: onSport,
                ),
                const SizedBox(height: PulseSpacing.space2),
                Text(
                  'Heart rate runs a few beats lower on the bike, so each sport keeps its own threshold.',
                  style: _ZoneText.small(c, size: 13),
                ),
              ],
            ),
            _MethodCard(selected: view.method, onSelected: onMethod),
          ],
          if (suggestion != null)
            _SuggestionBanner(
              suggestion: suggestion,
              onAccept: onAccept == null
                  ? null
                  : () => onAccept!(suggestion.id),
              onDismiss: onDismiss == null
                  ? null
                  : () => onDismiss!(suggestion.id),
            ),
          _ThresholdsCard(
            title: view.thresholdsTitle,
            rows: view.thresholds,
            editing: editing,
            onEdit: onEdit,
            onCancel: onCancelEdit,
            onSave: onSave,
          ),
          _ZonesCard(view: view),
        ]),
        _GarminCard(value: updateFromGarmin, onChanged: onUpdateFromGarmin),
      ],
    );
  }
}

/// The card's small text: [size] points on a 22-point line, `ink-faint` unless given a colour.
abstract final class _ZoneText {
  static TextStyle small(
    PulseColors c, {
    double size = 12,
    Color? color,
    FontWeight weight = FontWeight.w400,
  }) => PulseTextStyle.body.style.copyWith(
    fontSize: size,
    height: 22 / size,
    fontWeight: weight,
    fontVariations: [FontVariation('wght', weight.value.toDouble())],
    color: color ?? c.inkFaint,
  );
}

/// The tabs and the sports: a segmented control on `surface-1`.
class _Segments<T> extends StatelessWidget {
  const _Segments({
    required this.label,
    required this.options,
    required this.selected,
    required this.onSelected,
  });

  final String label;
  final List<(T, String)> options;
  final T selected;
  final ValueChanged<T>? onSelected;

  @override
  Widget build(BuildContext context) => Semantics(
    label: label,
    container: true,
    // On `surface-1`, so the light theme's hairline border, as on the cards.
    child: Container(
      foregroundDecoration: Theme.of(context).brightness == Brightness.light
          ? BoxDecoration(
              borderRadius: BorderRadius.circular(PulseRadius.md),
              border: Border.all(color: context.pulseColors.line),
            )
          : null,
      child: PulseSegmented<T>(
        options: options,
        selected: selected,
        onSelected: onSelected,
        height: 36,
        padding: PulseSpacing.space1,
        radius: PulseRadius.md,
        optionRadius: 10,
        background: (c) => c.surface1,
      ),
    ),
  );
}

/// The heart-rate method, as a list of radio options.
class _MethodCard extends StatelessWidget {
  const _MethodCard({required this.selected, required this.onSelected});

  final api.ZoneMethod selected;
  final ValueChanged<api.ZoneMethod>? onSelected;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final duration = context.pulseMotion.duration(PulseDurations.quick);
    return SettingsSurface(
      padding: const EdgeInsets.all(PulseSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(header: true, child: const SettingsOverline('Method')),
          const SizedBox(height: PulseSpacing.space3),
          for (final (i, (method, title, description))
              in heartRateMethods.indexed) ...[
            if (i > 0) const SizedBox(height: 6),
            Semantics(
              inMutuallyExclusiveGroup: true,
              checked: method == selected,
              button: true,
              label: title,
              excludeSemantics: true,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: onSelected == null ? null : () => onSelected!(method),
                child: AnimatedContainer(
                  duration: duration,
                  // The card's 1.5-point border draws as one pixel at 1×, so the padding takes the other half
                  // and the option is as tall as the card's.
                  padding: const EdgeInsets.symmetric(
                    vertical: 9.5,
                    horizontal: 11.5,
                  ),
                  decoration: BoxDecoration(
                    color: c.surface2,
                    borderRadius: BorderRadius.circular(PulseRadius.md),
                    border: Border.all(
                      width: 1.5,
                      color: method == selected ? c.ink : Colors.transparent,
                    ),
                  ),
                  child: Row(
                    children: [
                      _Radio(on: method == selected),
                      const SizedBox(width: PulseSpacing.space3),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              title,
                              style: _ZoneText.small(
                                c,
                                size: 14,
                                color: c.ink,
                                weight: FontWeight.w600,
                              ),
                            ),
                            Text(
                              description,
                              style: _ZoneText.small(c, color: c.inkMuted),
                            ),
                          ],
                        ),
                      ),
                    ],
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

class _Radio extends StatelessWidget {
  const _Radio({required this.on});

  final bool on;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    // The card's 20-point ring is its content box: with the 2-point border it is 24 across.
    return Container(
      width: 24,
      height: 24,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        border: Border.all(width: 2, color: on ? c.ink : c.inkFaint),
      ),
      child: Container(
        width: 9,
        height: 9,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: on ? c.ink : Colors.transparent,
        ),
      ),
    );
  }
}

/// A suggested threshold on `recovery-soft`, to use or keep the value in force.
class _SuggestionBanner extends StatelessWidget {
  const _SuggestionBanner({
    required this.suggestion,
    required this.onAccept,
    required this.onDismiss,
  });

  final SuggestionView suggestion;
  final VoidCallback? onAccept;
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Semantics(
      container: true,
      liveRegion: true,
      child: Container(
        padding: const EdgeInsets.all(14),
        decoration: BoxDecoration(
          color: c.recoverySoft,
          borderRadius: BorderRadius.circular(18),
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.only(top: 1),
              child: PulseIconView(
                PulseIcon.zones,
                size: 20,
                color: c.recovery,
              ),
            ),
            const SizedBox(width: PulseSpacing.space3),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(suggestion.title, style: SettingsText.title(c)),
                  Text(
                    suggestion.body,
                    style: _ZoneText.small(
                      c,
                      size: 13,
                      color: c.inkMuted,
                    ).copyWith(height: 18 / 13),
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: PulseSpacing.space2,
                    runSpacing: PulseSpacing.space2,
                    children: [
                      _Pill(
                        label: suggestion.accept,
                        fill: c.recovery,
                        ink: c.onAccent,
                        onTap: onAccept,
                      ),
                      _Pill(
                        label: suggestion.keep,
                        fill: c.surface2,
                        ink: c.ink,
                        onTap: onDismiss,
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A 36-point pill button with a 13-point semibold label.
class _Pill extends StatelessWidget {
  const _Pill({
    required this.label,
    required this.fill,
    required this.ink,
    required this.onTap,
  });

  final String label;
  final Color fill;
  final Color ink;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    enabled: onTap != null,
    label: label,
    excludeSemantics: true,
    child: GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: Container(
        height: 36,
        padding: const EdgeInsets.symmetric(horizontal: 14),
        decoration: BoxDecoration(
          color: fill,
          borderRadius: BorderRadius.circular(PulseRadius.pill),
        ),
        child: Center(
          widthFactor: 1,
          child: Text(
            label,
            style: _ZoneText.small(
              context.pulseColors,
              size: 13,
              color: ink,
              weight: FontWeight.w600,
            ),
          ),
        ),
      ),
    ),
  );
}

/// The kind's thresholds, each with its source and an edit button that opens a field under it.
class _ThresholdsCard extends StatelessWidget {
  const _ThresholdsCard({
    required this.title,
    required this.rows,
    required this.editing,
    required this.onEdit,
    required this.onCancel,
    required this.onSave,
  });

  final String title;
  final List<ThresholdRow> rows;
  final ZoneField? editing;
  final ValueChanged<ZoneField>? onEdit;
  final VoidCallback? onCancel;
  final void Function(ThresholdRow row, int value, ThresholdOrigin? origin)?
  onSave;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return SettingsSurface(
      padding: const EdgeInsets.fromLTRB(
        PulseSpacing.space4,
        PulseSpacing.space1,
        PulseSpacing.space4,
        PulseSpacing.space2,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.only(
              top: PulseSpacing.space3,
              bottom: PulseSpacing.space1,
            ),
            child: Semantics(header: true, child: SettingsOverline(title)),
          ),
          for (final (i, row) in rows.indexed)
            DecoratedBox(
              decoration: BoxDecoration(
                border: Border(
                  top: BorderSide(color: i == 0 ? Colors.transparent : c.line),
                ),
              ),
              child: Padding(
                padding: const EdgeInsets.only(top: 1),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _ThresholdLine(
                      row: row,
                      onEdit: row.field == null || onEdit == null
                          ? null
                          : () => onEdit!(row.field!),
                    ),
                    if (row.field != null && row.field == editing)
                      _ThresholdEditor(
                        key: ValueKey(row.field),
                        row: row,
                        onCancel: onCancel,
                        onSave: onSave == null
                            ? null
                            : (value, origin) => onSave!(row, value, origin),
                      ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _ThresholdLine extends StatelessWidget {
  const _ThresholdLine({required this.row, required this.onEdit});

  final ThresholdRow row;
  final VoidCallback? onEdit;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: PulseSpacing.space3),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(row.title, style: SettingsText.title(c)),
                Text(row.source, style: _ZoneText.small(c)),
              ],
            ),
          ),
          const SizedBox(width: 10),
          Text(
            row.value,
            style: SettingsText.numerals(c, size: 17, weight: FontWeight.w600),
          ),
          const SizedBox(width: 10),
          Semantics(
            button: true,
            label: 'Edit ${row.title}',
            excludeSemantics: true,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: onEdit,
              child: Container(
                width: 32,
                height: 32,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: c.surface2,
                  borderRadius: BorderRadius.circular(10),
                ),
                child: PulseIconView(
                  PulseIcon.chevronRight,
                  size: 16,
                  color: c.inkMuted,
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// A field under a threshold row: the new value, checked against the range the server takes, saved or cancelled.
class _ThresholdEditor extends StatefulWidget {
  const _ThresholdEditor({
    super.key,
    required this.row,
    required this.onCancel,
    required this.onSave,
  });

  final ThresholdRow row;
  final VoidCallback? onCancel;

  /// The value, and how it was found when the row offers a choice.
  final void Function(int value, ThresholdOrigin? origin)? onSave;

  @override
  State<_ThresholdEditor> createState() => _ThresholdEditorState();
}

class _ThresholdEditorState extends State<_ThresholdEditor> {
  late final TextEditingController _text;
  late ThresholdOrigin? _origin = widget.row.origin;
  String? _error;

  @override
  void initState() {
    super.initState();
    final current = widget.row.current;
    _text = TextEditingController(
      text: current == null
          ? ''
          : widget.row.input == ZoneInput.pace
          ? formatPace(current)
          : '$current',
    );
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _save() {
    final row = widget.row;
    final pace = row.input == ZoneInput.pace;
    final value = pace
        ? parsePace(_text.text)
        : int.tryParse(_text.text.trim());
    String show(int v) => pace ? formatPace(v) : '$v';
    if (value == null || value < row.min || value > row.max) {
      setState(
        () => _error =
            'Use ${pace ? 'a pace ' : ''}from ${show(row.min)} to ${show(row.max)} ${row.unit}.',
      );
      return;
    }
    widget.onSave?.call(value, _origin);
  }

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final pace = widget.row.input == ZoneInput.pace;
    return Padding(
      padding: const EdgeInsets.only(bottom: PulseSpacing.space3),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Container(
                  height: 40,
                  padding: const EdgeInsets.symmetric(
                    horizontal: PulseSpacing.space3,
                  ),
                  decoration: BoxDecoration(
                    color: c.surface2,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(
                      width: 1.5,
                      color: _error == null ? c.focus : c.stateLow,
                    ),
                  ),
                  child: Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _text,
                          autofocus: true,
                          keyboardType: pace
                              ? TextInputType.datetime
                              : TextInputType.number,
                          inputFormatters: [
                            FilteringTextInputFormatter.allow(
                              RegExp(pace ? r'[0-9:]' : r'[0-9]'),
                            ),
                          ],
                          textInputAction: TextInputAction.done,
                          onSubmitted: (_) => _save(),
                          cursorColor: c.ink,
                          style: SettingsText.numerals(
                            c,
                            size: 17,
                            weight: FontWeight.w600,
                          ),
                          decoration: InputDecoration.collapsed(
                            hintText: pace ? 'm:ss' : null,
                            hintStyle: SettingsText.numerals(
                              c,
                              size: 17,
                              color: c.inkFaint,
                            ),
                          ),
                        ),
                      ),
                      Text(
                        widget.row.unit,
                        style: _ZoneText.small(c, size: 13, color: c.inkMuted),
                      ),
                    ],
                  ),
                ),
              ),
              const SizedBox(width: PulseSpacing.space2),
              _Pill(
                label: 'Save',
                fill: c.recovery,
                ink: c.onAccent,
                onTap: widget.onSave == null ? null : _save,
              ),
              const SizedBox(width: PulseSpacing.space2),
              _Pill(
                label: 'Cancel',
                fill: c.surface2,
                ink: c.ink,
                onTap: widget.onCancel,
              ),
            ],
          ),
          if (_error case final error?) ...[
            const SizedBox(height: PulseSpacing.space1),
            Text(error, style: _ZoneText.small(c, color: c.stateLow)),
          ],
          if (widget.row.origins.length > 1) ...[
            const SizedBox(height: PulseSpacing.space2),
            Semantics(
              label: 'How you found it',
              container: true,
              child: Wrap(
                spacing: PulseSpacing.space2,
                runSpacing: PulseSpacing.space2,
                children: [
                  for (final o in widget.row.origins)
                    _Choice(
                      label: o.label,
                      selected: o == _origin,
                      onTap: () => setState(() => _origin = o),
                    ),
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// One of a short list of choices: a 32-point pill, outlined in the focus colour when chosen.
class _Choice extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          height: 32,
          padding: const EdgeInsets.symmetric(horizontal: 12),
          decoration: BoxDecoration(
            color: selected ? c.surface2 : Colors.transparent,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
            border: Border.all(
              width: selected ? 1.5 : 1,
              color: selected ? c.focus : c.line,
            ),
          ),
          child: Center(
            widthFactor: 1,
            child: Text(
              label,
              style: _ZoneText.small(
                c,
                size: 13,
                color: selected ? c.ink : c.inkMuted,
                weight: selected ? FontWeight.w600 : FontWeight.w400,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The zones: a bar of their shares in the zone colours, then a row each.
class _ZonesCard extends StatelessWidget {
  const _ZonesCard({required this.view});

  final KindView view;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final duration = context.pulseMotion.duration(PulseDurations.base);
    return SettingsSurface(
      padding: const EdgeInsets.all(PulseSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Semantics(
                  header: true,
                  child: SettingsOverline(view.zonesTitle),
                ),
              ),
              Text(view.unit, style: _ZoneText.small(c)),
            ],
          ),
          const SizedBox(height: PulseSpacing.space3),
          if (view.zones.isEmpty)
            Text(
              view.missing ?? '',
              style: _ZoneText.small(c, size: 14, color: c.inkMuted),
            )
          else ...[
            ExcludeSemantics(
              child: ClipRRect(
                borderRadius: BorderRadius.circular(PulseRadius.pill),
                child: SizedBox(
                  height: 14,
                  child: Row(
                    children: [
                      for (final (i, z) in view.zones.indexed) ...[
                        if (i > 0) const SizedBox(width: 2),
                        Expanded(
                          flex: z.weight,
                          child: AnimatedContainer(
                            duration: duration,
                            color: zoneColor(c, z.number),
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ),
            const SizedBox(height: PulseSpacing.space3),
            for (final z in view.zones)
              Semantics(
                container: true,
                label: 'Zone ${z.number}, ${z.name}, ${z.range} ${view.unit}',
                excludeSemantics: true,
                child: Container(
                  padding: const EdgeInsets.symmetric(vertical: 10),
                  decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: c.line)),
                  ),
                  child: Row(
                    children: [
                      SizedBox(
                        width: 34,
                        child: Text(
                          'Z${z.number}',
                          style: _ZoneText.small(
                            c,
                            size: 13,
                            color: zoneColor(c, z.number),
                            weight: FontWeight.w700,
                          ),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          z.name,
                          style: _ZoneText.small(
                            c,
                            size: 14,
                            color: c.inkMuted,
                          ),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Text(
                        z.range,
                        style: SettingsText.numerals(
                          c,
                          weight: FontWeight.w600,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
          ],
        ],
      ),
    );
  }
}

/// Update from Garmin, and the note that changing zones never rewrites history.
class _GarminCard extends StatelessWidget {
  const _GarminCard({required this.value, required this.onChanged});

  final bool value;
  final ValueChanged<bool>? onChanged;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return SettingsSurface(
      padding: const EdgeInsets.symmetric(
        horizontal: PulseSpacing.space4,
        vertical: PulseSpacing.space1,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(vertical: PulseSpacing.space3),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Update from Garmin', style: SettingsText.title(c)),
                      Text(
                        'When the watch detects a new max HR, LTHR or FTP, ask before changing zones',
                        style: _ZoneText.small(c, size: 13, color: c.inkMuted),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: PulseSpacing.space3),
                _ZoneSwitch(
                  value: value,
                  label: 'Update from Garmin',
                  onChanged: onChanged,
                ),
              ],
            ),
          ),
          Container(
            padding: const EdgeInsets.only(
              top: 10,
              bottom: PulseSpacing.space3,
            ),
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: c.line)),
            ),
            child: Text(
              'Past workouts keep the zones they were recorded with, so changing zones never rewrites history.',
              style: _ZoneText.small(c),
            ),
          ),
        ],
      ),
    );
  }
}

/// The card's switch: a 52 × 32 pill, `recovery` when on and `line` when off, with an `ink` knob.
class _ZoneSwitch extends StatelessWidget {
  const _ZoneSwitch({
    required this.value,
    required this.label,
    required this.onChanged,
  });

  final bool value;
  final String label;
  final ValueChanged<bool>? onChanged;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final motion = context.pulseMotion;
    final duration = motion.duration(PulseDurations.base);
    final curve = motion.curve(PulseCurves.spring);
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
          width: 52,
          height: 32,
          padding: const EdgeInsets.all(3),
          decoration: BoxDecoration(
            color: value ? c.recovery : c.line,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: AnimatedAlign(
            duration: duration,
            curve: curve,
            alignment: value ? Alignment.centerRight : Alignment.centerLeft,
            child: Container(
              width: 26,
              height: 26,
              decoration: BoxDecoration(color: c.ink, shape: BoxShape.circle),
            ),
          ),
        ),
      ),
    );
  }
}
