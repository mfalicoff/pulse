import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'exercise_search_screen.dart';
import 'muscles.dart';
import 'routines_data.dart';
import 'routines_widgets.dart';

/// Map an exercise (the exercise-muscles card): the muscles it works, each primary or secondary, or the same as an
/// exercise Pulse knows. Saved once for the account, so every routine that names the exercise uses it. Pops with
/// the saved [Exercise].
class ExerciseMusclesScreen extends ConsumerStatefulWidget {
  const ExerciseMusclesScreen({
    super.key,
    required this.back,
    required this.name,
    this.exerciseId,
    this.muscles = const [],
    this.exercises,
  });

  /// The back link's label: the routine this was opened from.
  final String back;

  /// The exercise's name, as the routine writes it.
  final String name;

  /// The exercise it is mapped to now, if any: a catalogue exercise or one of the account's own.
  final String? exerciseId;

  /// The muscles it works now.
  final List<MuscleLoad> muscles;

  /// The exercises Pulse knows, instead of the server's.
  final List<Exercise>? exercises;

  @override
  ConsumerState<ExerciseMusclesScreen> createState() =>
      _ExerciseMusclesScreenState();
}

/// A catalogue exercise to give as an example of "Same as an exercise Pulse knows": the first that shares a word
/// with [name] ("Meadows row" → "One-arm dumbbell row"), or null.
Exercise? sameAsExample(String name, List<Exercise> exercises) {
  List<String> words(String s) => s
      .toLowerCase()
      .split(RegExp('[^a-z0-9]+'))
      .where((w) => w.length >= 3)
      .toList();
  final mine = words(name).toSet();
  for (final e in exercises) {
    if (e.source != ExerciseSource.catalogue) continue;
    if (e.name.toLowerCase() == name.toLowerCase()) continue;
    if (words(e.name).any(mine.contains)) return e;
  }
  return null;
}

class _ExerciseMusclesScreenState extends ConsumerState<ExerciseMusclesScreen> {
  late final List<(Muscle, MuscleRole)> _picked = [
    for (final m in widget.muscles) (m.muscle, m.role),
  ];
  bool _saving = false;
  String? _problem;

  bool get _canSave =>
      !_saving && _picked.any((m) => m.$2 == MuscleRole.primary);

  void _add(Muscle muscle) => setState(() {
    // The first muscle is the one the exercise is for; the rest help it.
    final role = _picked.any((m) => m.$2 == MuscleRole.primary)
        ? MuscleRole.secondary
        : MuscleRole.primary;
    _picked.add((muscle, role));
  });

  void _setRole(Muscle muscle, MuscleRole role) => setState(() {
    final i = _picked.indexWhere((m) => m.$1 == muscle);
    _picked[i] = (muscle, role);
  });

  void _remove(Muscle muscle) =>
      setState(() => _picked.removeWhere((m) => m.$1 == muscle));

  /// Saves [request]: changes the account's own exercise when it is mapped to one, else adds one.
  Future<void> _save(Exercise? current, ExerciseRequest request) async {
    setState(() {
      _saving = true;
      _problem = null;
    });
    final api = ref.read(apiProvider);
    try {
      final saved = current?.source == ExerciseSource.custom
          ? await api.updateExercise(current!.id, request)
          : await api.createExercise(request);
      ref.invalidate(exercisesProvider);
      if (mounted) Navigator.of(context).pop(saved);
    } catch (e) {
      if (mounted) setState(() => _problem = problemMessage(e));
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _sameAs(Exercise? current, List<Exercise> all) async {
    final choice = await Navigator.of(context).push<ExerciseChoice>(
      MaterialPageRoute(
        builder: (_) => ExerciseSearchScreen(
          back: widget.name,
          catalogueOnly: true,
          exercises: widget.exercises,
        ),
      ),
    );
    if (choice is! PickedExercise || !mounted) return;
    await _save(
      current,
      ExerciseRequest(name: widget.name, sameAs: choice.exercise.id),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final all =
        widget.exercises ??
        ref.watch(exercisesProvider).value ??
        const <Exercise>[];
    final current = all.where((e) => e.id == widget.exerciseId).firstOrNull;
    final example = sameAsExample(widget.name, all);
    final picked = {for (final m in _picked) m.$1};
    return PulsePage(
      back: widget.back,
      onBack: () => Navigator.of(context).maybePop(),
      title: widget.name,
      lede: switch (current?.source) {
        null =>
          "Pulse doesn't know this exercise yet. Pick the muscles it works, once; every routine with it uses the "
              'same mapping.',
        ExerciseSource.catalogue =>
          'Pulse knows this exercise. Change the muscles it works here, once; every routine with it uses your '
              'mapping.',
        ExerciseSource.custom => 'Your mapping for this exercise. Every routine with it uses the same one.',
      },
      footer: PulseButton(
        label: 'Save muscles',
        busy: _saving,
        onPressed: _canSave
            ? () => _save(
                current,
                ExerciseRequest(
                  name: current?.source == ExerciseSource.custom
                      ? current!.name
                      : widget.name,
                  muscles: [
                    for (final (muscle, role) in _picked)
                      MuscleRequest(muscle: muscle, role: role),
                  ],
                  modifier: current?.modifier,
                ),
              )
            : null,
      ),
      children: [
        PulseListCard(
          children: [
            PulseRow(
              onTap: _saving ? null : () => _sameAs(current, all),
              semanticLabel: 'Same as an exercise Pulse knows',
              children: [
                const PulseIconTile(PulseIcon.sync),
                Expanded(
                  child: PulseRowText(
                    title: 'Same as an exercise Pulse knows',
                    lines: [
                      (
                        example == null
                            ? "Pick one from Pulse's catalogue"
                            : 'For example, ${example.name.toLowerCase()}',
                        null,
                      ),
                    ],
                  ),
                ),
                const PulseChevron(),
              ],
            ),
          ],
        ),
        PulseSection(
          title: 'Works',
          trailing: 'a primary muscle counts a full set',
          child: PulseListCard(
            children: [
              if (_picked.isEmpty)
                PulseRow(
                  children: [
                    Expanded(
                      child: Text(
                        'Add the muscles it works from the list below.',
                        style: PulseRowText.subStyle(colors),
                      ),
                    ),
                  ],
                ),
              for (final (muscle, role) in _picked)
                PulseRow(
                  children: [
                    Expanded(
                      child: Text(
                        muscleName(muscle),
                        style: PulseRowText.titleStyle(colors),
                      ),
                    ),
                    RoleSegment(
                      muscle: muscleName(muscle),
                      role: role,
                      onChanged: (r) => _setRole(muscle, r),
                    ),
                    _RemoveButton(
                      label: 'Remove ${muscleName(muscle)}',
                      onTap: () => _remove(muscle),
                    ),
                  ],
                ),
            ],
          ),
        ),
        PulseSection(
          title: 'Add a muscle',
          child: PulseCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final (i, (group, muscles)) in [
                  for (final (group, muscles) in muscleGroups)
                    if (muscles.where((m) => !picked.contains(m)).toList()
                        case final left when left.isNotEmpty)
                      (group, left),
                ].indexed) ...[
                  if (i > 0) const SizedBox(height: 14),
                  Text(
                    group,
                    style: PulseSection.noteStyle(colors, 13).copyWith(
                      fontWeight: FontWeight.w600,
                      fontVariations: const [FontVariation('wght', 600)],
                    ),
                  ),
                  const SizedBox(height: PulseSpacing.space2),
                  Wrap(
                    spacing: PulseSpacing.space2,
                    runSpacing: PulseSpacing.space2,
                    children: [
                      for (final m in muscles)
                        MuscleChip(label: muscleName(m), onTap: () => _add(m)),
                    ],
                  ),
                ],
              ],
            ),
          ),
        ),
        if (_problem case final problem?)
          PulseBanner.error(
            title: "Couldn't save the muscles",
            message: problem,
          ),
      ],
    );
  }
}

/// Secondary or primary, as a segmented control 176 points wide inside its padding. A stabiliser (which only the API sets) shows neither.
class RoleSegment extends StatelessWidget {
  const RoleSegment({
    super.key,
    required this.muscle,
    required this.role,
    required this.onChanged,
  });

  final String muscle;
  final MuscleRole role;
  final ValueChanged<MuscleRole> onChanged;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    Widget part(String label, MuscleRole value) {
      final on = role == value;
      return Expanded(
        child: Semantics(
          button: true,
          selected: on,
          label: '$muscle $label',
          excludeSemantics: true,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () => onChanged(value),
            child: Container(
              height: 34,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: on ? colors.ink : Colors.transparent,
                borderRadius: BorderRadius.circular(10),
              ),
              // Shrinks rather than overflows with larger text.
              child: FittedBox(
                fit: BoxFit.scaleDown,
                child: Text(
                  label,
                  style: PulseTextStyle.label.style.copyWith(
                    fontWeight: FontWeight.w600,
                    fontVariations: const [FontVariation('wght', 600)],
                    color: on ? colors.onAccent : colors.inkMuted,
                  ),
                ),
              ),
            ),
          ),
        ),
      );
    }

    return Container(
      // 176 points inside its 3-point padding, as the card's `width: 176px` without border-box is.
      width: 176 + 6,
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: colors.surface2,
        borderRadius: BorderRadius.circular(12),
      ),
      child: Row(
        children: [
          part('Secondary', MuscleRole.secondary),
          const SizedBox(width: PulseSpacing.space1),
          part('Primary', MuscleRole.primary),
        ],
      ),
    );
  }
}

class _RemoveButton extends StatelessWidget {
  const _RemoveButton({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          width: 32,
          height: 32,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(10),
          ),
          child: CustomPaint(
            size: const Size.square(14),
            painter: CrossPainter(colors.inkMuted),
          ),
        ),
      ),
    );
  }
}

/// "+ Chest": a 36-point `surface-2` pill that adds a muscle.
class MuscleChip extends StatelessWidget {
  const MuscleChip({super.key, required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      label: 'Add $label',
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          height: 36,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              PulseIconView(PulseIcon.plus, size: 14, color: colors.inkMuted),
              const SizedBox(width: 6),
              Text(
                label,
                style: PulseTextStyle.label.style.copyWith(
                  fontWeight: FontWeight.w600,
                  fontVariations: const [FontVariation('wght', 600)],
                  color: colors.inkMuted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
