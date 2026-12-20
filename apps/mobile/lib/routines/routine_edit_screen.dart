import 'dart:math' as math;

import 'package:flutter/semantics.dart' show CustomSemanticsAction;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'exercise_muscles_screen.dart';
import 'exercise_search_screen.dart';
import 'muscles.dart';
import 'routes.dart';
import 'routines_data.dart';
import 'routines_widgets.dart';

/// Where a routine sits in the rotation, for the edit card's "In the rotation" row: the names of the rest of the
/// rotation in order ([others]), and the routine's place among them ([position], 0 for first), or null outside it.
typedef RoutineRotationRow = ({List<String> others, int? position});

/// The rotation row of the routine [id] (null for a new one) among the account's [routines].
RoutineRotationRow rotationRowOf(List<Routine> routines, String? id) {
  final rotation = rotationOf(routines);
  final at = rotation.indexWhere((r) => r.id == id);
  return (
    others: [
      for (final r in rotation)
        if (r.id != id) r.name,
    ],
    position: at < 0 ? null : at,
  );
}

/// One exercise of the routine being edited.
class DraftExercise {
  DraftExercise({
    required this.name,
    this.exerciseId,
    required this.sets,
    required this.repsMin,
    required this.repsMax,
    this.rir,
    this.muscles = const [],
    this.mapped = false,
  });

  factory DraftExercise.of(RoutineExercise e) => DraftExercise(
    name: e.name,
    exerciseId: e.exerciseId,
    sets: e.sets,
    repsMin: e.repsMin,
    repsMax: e.repsMax,
    rir: e.rir,
    muscles: e.muscles,
    mapped: e.mapped,
  );

  /// An exercise picked from the catalogue (or the account's own), with the usual 3 × 10 to start.
  factory DraftExercise.picked(Exercise e) => DraftExercise(
    name: e.name,
    exerciseId: e.id,
    sets: 3,
    repsMin: 10,
    repsMax: 10,
    muscles: e.muscles,
    mapped: true,
  );

  /// An exercise Pulse doesn't know yet, with the usual 3 × 10 to start. It is mapped to muscles afterwards.
  factory DraftExercise.named(String name) =>
      DraftExercise(name: name, sets: 3, repsMin: 10, repsMax: 10);

  /// Keeps the row's state while it is dragged.
  final key = GlobalKey();

  String name;
  String? exerciseId;
  int sets;
  int repsMin;
  int repsMax;

  /// Its own reps in reserve, kept as the routine has it (null for the server's default).
  int? rir;
  List<MuscleLoad> muscles;
  bool mapped;

  RoutineExerciseRequest toRequest() => RoutineExerciseRequest(
    name: name,
    exerciseId: exerciseId,
    sets: sets,
    repsMin: repsMin,
    repsMax: repsMax,
    rir: rir,
  );
}

/// Edit a routine (the routine-edit card): its name, usual length and exercises with their template sets and reps,
/// and the hard sets per session they give each muscle. An exercise opens its muscle mapping, its sets × reps a
/// picker, and its handle drags it. Opened for a new routine when [routineId] and [initial] are null.
class RoutineEditScreen extends ConsumerStatefulWidget {
  const RoutineEditScreen({
    super.key,
    this.routineId,
    this.initial,
    this.rotation,
  });

  /// The routine to load from the server.
  final String? routineId;

  /// The routine to edit, already loaded.
  final Routine? initial;

  /// The routine's place in the rotation, instead of the server's list.
  final RoutineRotationRow? rotation;

  /// The usual length a new routine starts at, and the step of the − and + buttons, in minutes.
  static const defaultMinutes = 60;
  static const minutesStep = 5;

  @override
  ConsumerState<RoutineEditScreen> createState() => _RoutineEditScreenState();
}

class _RoutineEditScreenState extends ConsumerState<RoutineEditScreen> {
  final _name = TextEditingController();
  Routine? _routine;
  Object? _loadError;
  bool _loading = false;

  int? _minutes;

  /// Whether the user turned the rotation switch: null until they do, so saving leaves the rotation as it is.
  bool? _inRotation;
  List<DraftExercise> _exercises = [];

  bool _saving = false;
  String? _nameProblem;
  String? _saveProblem;

  bool get _isNew => widget.routineId == null && widget.initial == null;

  @override
  void initState() {
    super.initState();
    if (widget.initial case final routine?) {
      _start(routine);
    } else if (widget.routineId != null) {
      _load();
    } else {
      _minutes = RoutineEditScreen.defaultMinutes;
    }
  }

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  /// Typing clears the name's problem and decides whether the routine can be saved.
  void _nameChanged(String _) => setState(() => _nameProblem = null);

  void _start(Routine routine) {
    _routine = routine;
    _name.text = routine.name;
    _minutes = routine.usualMinutes;
    _exercises = [for (final e in routine.exercises) DraftExercise.of(e)];
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _loadError = null;
    });
    try {
      final routine = await ref.read(apiProvider).getRoutine(widget.routineId!);
      if (!mounted) return;
      setState(() => _start(routine));
    } catch (e) {
      if (mounted) setState(() => _loadError = e);
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  String get _title => _routine?.name ?? 'New routine';

  bool get _canSave =>
      _name.text.trim().isNotEmpty && _exercises.isNotEmpty && !_saving;

  Future<void> _save() async {
    setState(() {
      _saving = true;
      _saveProblem = null;
      _nameProblem = null;
    });
    final request = RoutineRequest(
      name: _name.text.trim(),
      usualMinutes: _minutes,
      inRotation: _inRotation,
      exercises: [for (final e in _exercises) e.toRequest()],
    );
    final api = ref.read(apiProvider);
    try {
      final id = _routine?.id;
      if (id == null) {
        await api.createRoutine(request);
      } else {
        await api.replaceRoutine(id, request);
      }
      ref.invalidate(routineListProvider);
      if (mounted) goBack(context, RoutineRoutes.list);
    } on ApiException catch (e) {
      if (!mounted) return;
      setState(() {
        if (e.code == 'routine_name_taken') {
          _nameProblem = 'You already have a routine with this name.';
        } else {
          _saveProblem = problemMessage(e);
        }
      });
    } catch (e) {
      if (mounted) setState(() => _saveProblem = problemMessage(e));
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _delete() async {
    final routine = _routine;
    if (routine == null) return;
    final sure = await showAdaptiveDialog<bool>(
      context: context,
      builder: (context) => AlertDialog.adaptive(
        title: Text('Delete ${routine.name}?'),
        content: const Text(
          'Pulse forgets this routine and its exercises. Your MacroFactor program stays as it is.',
        ),
        actions: [
          adaptiveAction(
            context,
            label: 'Cancel',
            onPressed: () => Navigator.pop(context, false),
          ),
          adaptiveAction(
            context,
            label: 'Delete',
            destructive: true,
            onPressed: () => Navigator.pop(context, true),
          ),
        ],
      ),
    );
    if (sure != true || !mounted) return;
    setState(() {
      _saving = true;
      _saveProblem = null;
    });
    try {
      await ref.read(apiProvider).deleteRoutine(routine.id);
      ref.invalidate(routineListProvider);
      if (mounted) goBack(context, RoutineRoutes.list);
    } catch (e) {
      if (mounted) setState(() => _saveProblem = problemMessage(e));
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _addExercise() async {
    final picked = await Navigator.of(context).push<ExerciseChoice>(
      MaterialPageRoute(builder: (_) => ExerciseSearchScreen(back: _title)),
    );
    if (picked == null || !mounted) return;
    setState(
      () => _exercises.add(switch (picked) {
        PickedExercise(:final exercise) => DraftExercise.picked(exercise),
        NewExercise(:final name) => DraftExercise.named(name),
      }),
    );
  }

  Future<void> _map(DraftExercise exercise) async {
    final mapped = await Navigator.of(context).push<Exercise>(
      MaterialPageRoute(
        builder: (_) => ExerciseMusclesScreen(
          back: _title,
          name: exercise.name,
          exerciseId: exercise.mapped ? exercise.exerciseId : null,
          muscles: exercise.muscles,
        ),
      ),
    );
    if (mapped == null || !mounted) return;
    // The mapping holds for every exercise of that name, in this routine and the others.
    ref.invalidate(routineListProvider);
    setState(() {
      for (final e in _exercises) {
        if (e == exercise ||
            (!e.mapped &&
                e.name.toLowerCase() == exercise.name.toLowerCase())) {
          e
            ..exerciseId = mapped.id
            ..muscles = mapped.muscles
            ..mapped = true;
        }
      }
    });
  }

  Future<void> _editSets(DraftExercise exercise) async {
    final remove = await showSetsSheet(
      context,
      exercise: exercise,
      onChanged: () => setState(() {}),
    );
    if (remove == true && mounted) {
      setState(() => _exercises.remove(exercise));
    }
  }

  // Dragging an exercise: the one dragged, how far it has moved in all, and how far from where it now sits.
  DraftExercise? _dragged;
  double _dragTotal = 0;
  double _dragOffset = 0;

  void _dragStart(DraftExercise e) => setState(() {
    _dragged = e;
    _dragTotal = 0;
    _dragOffset = 0;
  });

  /// Moves the dragged exercise to follow a drag [total] points from where it started, swapping it with a
  /// neighbour once it is past half the neighbour's height.
  void _dragTo(double total) {
    final e = _dragged;
    if (e == null) return;
    setState(() {
      _dragOffset += total - _dragTotal;
      _dragTotal = total;
      var i = _exercises.indexOf(e);
      while (true) {
        if (_dragOffset > 0 && i < _exercises.length - 1) {
          final h = _rowHeight(_exercises[i + 1]);
          if (_dragOffset < h / 2) break;
          _exercises.insert(i + 1, _exercises.removeAt(i));
          _dragOffset -= h;
          i++;
        } else if (_dragOffset < 0 && i > 0) {
          final h = _rowHeight(_exercises[i - 1]);
          if (-_dragOffset < h / 2) break;
          _exercises.insert(i - 1, _exercises.removeAt(i));
          _dragOffset += h;
          i--;
        } else {
          break;
        }
      }
    });
  }

  double _rowHeight(DraftExercise e) =>
      (e.key.currentContext?.findRenderObject() as RenderBox?)?.size.height ??
      0;

  void _dragEnd() => setState(() {
    _dragged = null;
    _dragOffset = 0;
    _dragTotal = 0;
  });

  /// Moves [e] one place up (-1) or down (1), for screen readers.
  void _move(DraftExercise e, int by) => setState(() {
    final i = _exercises.indexOf(e);
    _exercises.insert(i + by, _exercises.removeAt(i));
  });

  @override
  Widget build(BuildContext context) {
    final routineLoaded = !_loading && _loadError == null;
    return PulsePage(
      back: 'Routines',
      onBack: () => goBack(context, RoutineRoutes.list),
      title: _title,
      footer: routineLoaded
          ? Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                PulseButton(
                  label: 'Save routine',
                  busy: _saving,
                  onPressed: _canSave ? _save : null,
                ),
                if (!_isNew) ...[
                  const SizedBox(height: PulseSpacing.space2),
                  PulseButton(
                    label: 'Delete routine',
                    kind: PulseButtonKind.ghost,
                    color: (c) => c.stateLow,
                    onPressed: _saving ? null : _delete,
                  ),
                ],
              ],
            )
          : null,
      children: [
        if (_loading)
          Center(
            child: SizedBox.square(
              dimension: PulseSpacing.space5,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: context.pulseColors.inkMuted,
              ),
            ),
          )
        else if (_loadError case final error?) ...[
          PulseBanner.error(
            title: "Couldn't load this routine",
            message: problemMessage(error),
          ),
          PulseButton(
            label: 'Try again',
            kind: PulseButtonKind.secondary,
            onPressed: _load,
          ),
        ] else ...[
          _settings(context),
          PulseSection(
            title: 'Exercises',
            trailing: 'sets × reps',
            child: _exerciseList(context),
          ),
          if (_exercises.isNotEmpty) HardSetsCard(exercises: _exercises),
          if (_saveProblem case final problem?)
            PulseBanner.error(
              title: "Couldn't save the routine",
              message: problem,
            ),
        ],
      ],
    );
  }

  /// The rotation row: the one given, else from the server's list once it is loaded.
  RoutineRotationRow? _rotationRow() {
    if (widget.rotation case final given?) return given;
    final list = ref.watch(routineListProvider).value;
    if (list == null) return null;
    return rotationRowOf(list.routines, _routine?.id ?? widget.routineId);
  }

  Widget _settings(BuildContext context) {
    final rotation = _rotationRow();
    final inRotation = _inRotation ?? rotation?.position != null;
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          PulseTextField(
            label: 'Name',
            controller: _name,
            error: _nameProblem != null,
            message: _nameProblem,
            note: 'Use the same name as in MacroFactor, so sessions link by themselves.',
            textCapitalization: TextCapitalization.words,
            textInputAction: TextInputAction.done,
            onChanged: _nameChanged,
          ),
          const _CardDivider(),
          SettingRow(
            title: 'Usual length',
            subtitle: 'Sets scale with session length',
            trailing: PulseStepper(
              value: _minutes?.toString() ?? '–',
              unit: ' min',
              label: 'Usual length',
              onMinus: () => setState(
                () => _minutes = math.max(
                  RoutineEditScreen.minutesStep,
                  (_minutes ?? RoutineEditScreen.defaultMinutes) -
                      RoutineEditScreen.minutesStep,
                ),
              ),
              onPlus: () => setState(
                () => _minutes = math.min(
                  600,
                  (_minutes ?? RoutineEditScreen.defaultMinutes) +
                      (_minutes == null ? 0 : RoutineEditScreen.minutesStep),
                ),
              ),
            ),
          ),
          if (rotation != null) ...[
            const _CardDivider(),
            SettingRow(
              title: 'In the rotation',
              subtitle: rotationWhere(
                others: rotation.others,
                position: rotation.position,
                inRotation: inRotation,
              ),
              trailing: PulseSwitch(
                value: inRotation,
                label: 'In the rotation',
                onChanged: (on) => setState(() => _inRotation = on),
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _exerciseList(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      padding: const EdgeInsets.symmetric(horizontal: PulseSpacing.space4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (_exercises.isNotEmpty) ...[
            for (final (i, e) in _exercises.indexed)
              Transform.translate(
                key: e.key,
                offset: Offset(0, _dragged == e ? _dragOffset : 0),
                // Always a ColoredBox, so starting a drag doesn't rebuild the row under the finger.
                child: ColoredBox(
                  color: _dragged == e ? colors.surface3 : Colors.transparent,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (i > 0) const PulseDivider(),
                      GestureDetector(
                        onLongPressStart: (_) => _dragStart(e),
                        onLongPressMoveUpdate: (d) =>
                            _dragTo(d.offsetFromOrigin.dy),
                        onLongPressEnd: (_) => _dragEnd(),
                        child: _ExerciseRow(
                          exercise: e,
                          onTap: () => _map(e),
                          onSets: () => _editSets(e),
                          onDragStart: () => _dragStart(e),
                          onDrag: (dy) => _dragTo(_dragTotal + dy),
                          onDragEnd: _dragEnd,
                          onMove: (by) => _move(e, by),
                          first: i == 0,
                          last: i == _exercises.length - 1,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            const PulseDivider(),
          ],
          PulseRow(
            onTap: _addExercise,
            semanticLabel: 'Add exercise',
            children: [
              PulseIconView(PulseIcon.plus, size: 20, color: colors.inkMuted),
              Text(
                'Add exercise',
                style: PulseTextStyle.body.style.copyWith(
                  fontWeight: FontWeight.w600,
                  fontVariations: const [FontVariation('wght', 600)],
                  color: colors.inkMuted,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// The 1px divider between a card's settings, 12 points from each.
class _CardDivider extends StatelessWidget {
  const _CardDivider();

  @override
  Widget build(BuildContext context) => const Padding(
    padding: EdgeInsets.symmetric(vertical: PulseSpacing.space3),
    child: PulseDivider(),
  );
}

class _ExerciseRow extends StatelessWidget {
  const _ExerciseRow({
    required this.exercise,
    required this.onTap,
    required this.onSets,
    required this.onDragStart,
    required this.onDrag,
    required this.onDragEnd,
    required this.onMove,
    required this.first,
    required this.last,
  });

  final DraftExercise exercise;
  final VoidCallback onTap;
  final VoidCallback onSets;

  /// The handle's drag: it starts, moves by a number of points, and ends.
  final VoidCallback onDragStart;
  final ValueChanged<double> onDrag;
  final VoidCallback onDragEnd;

  /// Moves the exercise one place up (-1) or down (1).
  final ValueChanged<int> onMove;
  final bool first;
  final bool last;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final e = exercise;
    final line = e.mapped
        ? (musclesLine(e.muscles), null)
        : ('Muscles not set · tap to map', colors.stateMid);
    return PulseRow(
      onTap: onTap,
      semanticLabel: '${e.name}, ${line.$1}',
      children: [
        Semantics(
          container: true,
          label: 'Reorder ${e.name}',
          customSemanticsActions: {
            if (!first)
              const CustomSemanticsAction(label: 'Move up'): () => onMove(-1),
            if (!last)
              const CustomSemanticsAction(label: 'Move down'): () => onMove(1),
          },
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onVerticalDragStart: (_) => onDragStart(),
            onVerticalDragUpdate: (d) => onDrag(d.delta.dy),
            onVerticalDragEnd: (_) => onDragEnd(),
            onVerticalDragCancel: onDragEnd,
            child: CustomPaint(
              size: const Size.square(16),
              painter: DragHandlePainter(colors.inkFaint),
            ),
          ),
        ),
        Expanded(
          child: PulseRowText(title: e.name, lines: [line]),
        ),
        Semantics(
          button: true,
          label: 'Sets and reps, ${setsAndReps(e.sets, e.repsMin, e.repsMax)}',
          excludeSemantics: true,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: onSets,
            child: SetsBadge(setsAndReps(e.sets, e.repsMin, e.repsMax)),
          ),
        ),
        const PulseChevron(),
      ],
    );
  }
}

/// "Hard sets per session" (the routine-edit card): the hard sets each muscle gets from the routine's mapped
/// exercises, as bars on a scale of at least 12, and a note naming the exercises that aren't counted yet.
class HardSetsCard extends StatelessWidget {
  const HardSetsCard({super.key, required this.exercises});

  final List<DraftExercise> exercises;

  /// The bars' scale never drops under this many hard sets, so a light routine reads as light.
  static const scale = 12.0;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final sets = hardSets([
      for (final e in exercises)
        if (e.mapped) (sets: e.sets, muscles: e.muscles),
    ]);
    final top = sets.isEmpty ? scale : math.max(scale, sets.first.$2);
    final unmapped = <String>[];
    for (final e in exercises) {
      if (!e.mapped && !unmapped.contains(e.name)) unmapped.add(e.name);
    }
    final rowName = PulseSection.noteStyle(colors, 13).copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: colors.ink,
    );
    final value = PulseTextStyle.metric.style.copyWith(
      fontSize: 13,
      height: 22 / 13,
      fontWeight: FontWeight.w400,
      fontVariations: const [FontVariation('wght', 400)],
      letterSpacing: 0,
      color: colors.ink,
    );
    final rows = <Widget>[
      Row(
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          const Expanded(child: PulseOverline('Hard sets per session')),
          Text('at RIR 2', style: PulseSection.noteStyle(colors, 12)),
        ],
      ),
      for (final (muscle, v) in sets)
        Semantics(
          label: '${muscleName(muscle)}, ${formatSets(v)} hard sets',
          excludeSemantics: true,
          child: Row(
            children: [
              SizedBox(
                width: 96,
                child: Text(muscleName(muscle), style: rowName),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Container(
                  height: 10,
                  alignment: Alignment.centerLeft,
                  decoration: BoxDecoration(
                    color: colors.surface2,
                    borderRadius: BorderRadius.circular(PulseRadius.pill),
                  ),
                  child: FractionallySizedBox(
                    widthFactor: v / top,
                    heightFactor: 1,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: colors.muscle,
                        borderRadius: BorderRadius.circular(PulseRadius.pill),
                      ),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 10),
              SizedBox(
                width: 36,
                child: Text(
                  formatSets(v),
                  style: value,
                  textAlign: TextAlign.right,
                ),
              ),
            ],
          ),
        ),
      if (unmapped.isNotEmpty)
        Text(
          unmapped.length == 1
              ? "${unmapped.single} isn't counted until its muscles are set."
              : "${joinWords(unmapped)} aren't counted until their muscles are set.",
          style: PulseRowText.subStyle(colors, colors.stateMid),
        ),
    ];
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, row) in rows.indexed) ...[
            if (i > 0) const SizedBox(height: PulseSpacing.space3),
            row,
          ],
        ],
      ),
    );
  }
}

/// The sets × reps picker for [exercise]: steppers for its template sets and its rep range, Done, and removing the
/// exercise from the routine. Changes apply as they're made ([onChanged]); completes with true to remove it.
Future<bool?> showSetsSheet(
  BuildContext context, {
  required DraftExercise exercise,
  required VoidCallback onChanged,
}) {
  final colors = context.pulseColors;
  return showModalBottomSheet<bool>(
    context: context,
    isScrollControlled: true,
    backgroundColor: colors.surface1,
    barrierColor: colors.scrim,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(PulseRadius.xl)),
    ),
    builder: (context) => StatefulBuilder(
      builder: (context, setSheet) {
        void change(void Function() edit) {
          setSheet(edit);
          onChanged();
        }

        final e = exercise;
        return SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              PulseSpacing.space5,
              PulseSpacing.space3,
              PulseSpacing.space5,
              28,
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Center(
                  child: Container(
                    width: 36,
                    height: 4,
                    margin: const EdgeInsets.only(bottom: PulseSpacing.space1),
                    decoration: BoxDecoration(
                      color: colors.line,
                      borderRadius: BorderRadius.circular(2),
                    ),
                  ),
                ),
                const SizedBox(height: PulseSpacing.space4),
                Text(
                  e.name,
                  style: PulseTextStyle.bodyL.style.copyWith(
                    fontWeight: FontWeight.w600,
                    fontVariations: const [FontVariation('wght', 600)],
                    color: colors.ink,
                  ),
                ),
                const SizedBox(height: PulseSpacing.space4),
                SettingRow(
                  title: 'Sets',
                  subtitle: 'Template sets each session',
                  trailing: PulseStepper(
                    value: '${e.sets}',
                    label: 'Sets',
                    onMinus: e.sets > 1 ? () => change(() => e.sets--) : null,
                    onPlus: e.sets < 20 ? () => change(() => e.sets++) : null,
                  ),
                ),
                const SizedBox(height: PulseSpacing.space3),
                SettingRow(
                  title: 'Fewest reps',
                  subtitle: 'The bottom of the range',
                  trailing: PulseStepper(
                    value: '${e.repsMin}',
                    label: 'Fewest reps',
                    onMinus: e.repsMin > 1
                        ? () => change(() => e.repsMin--)
                        : null,
                    onPlus: e.repsMin < 100
                        ? () => change(() {
                            e.repsMin++;
                            if (e.repsMax < e.repsMin) e.repsMax = e.repsMin;
                          })
                        : null,
                  ),
                ),
                const SizedBox(height: PulseSpacing.space3),
                SettingRow(
                  title: 'Most reps',
                  subtitle: 'The same for a fixed count',
                  trailing: PulseStepper(
                    value: '${e.repsMax}',
                    label: 'Most reps',
                    onMinus: e.repsMax > e.repsMin
                        ? () => change(() => e.repsMax--)
                        : null,
                    onPlus: e.repsMax < 100
                        ? () => change(() => e.repsMax++)
                        : null,
                  ),
                ),
                const SizedBox(height: PulseSpacing.space4),
                PulseButton(
                  label: 'Done',
                  onPressed: () => Navigator.pop(context, false),
                ),
                const SizedBox(height: PulseSpacing.space2),
                PulseButton(
                  label: 'Remove from routine',
                  kind: PulseButtonKind.ghost,
                  color: (c) => c.stateLow,
                  onPressed: () => Navigator.pop(context, true),
                ),
              ],
            ),
          ),
        );
      },
    ),
  );
}
