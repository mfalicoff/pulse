import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'muscles.dart';
import 'routines_data.dart';

/// What the search picked: an exercise Pulse knows, or a name it doesn't know yet.
sealed class ExerciseChoice {
  const ExerciseChoice();
}

/// An exercise from the catalogue or the account's own.
class PickedExercise extends ExerciseChoice {
  const PickedExercise(this.exercise);

  final Exercise exercise;
}

/// A name Pulse doesn't know, typed as the program writes it. It is mapped to muscles afterwards.
class NewExercise extends ExerciseChoice {
  const NewExercise(this.name);

  final String name;
}

/// A search of Pulse's exercise catalogue and the account's own exercises, a list in the style of the routine-edit
/// card (its notes: "Add exercise opens a search of Pulse's exercise catalogue"). Pops with the [ExerciseChoice].
/// With [catalogueOnly] it lists the catalogue alone and offers no new name, for "Same as an exercise Pulse knows".
class ExerciseSearchScreen extends ConsumerStatefulWidget {
  const ExerciseSearchScreen({
    super.key,
    required this.back,
    this.catalogueOnly = false,
    this.exercises,
  });

  /// The back link's label: the screen this one was opened from.
  final String back;

  final bool catalogueOnly;

  /// The exercises to search instead of the server's.
  final List<Exercise>? exercises;

  /// How many matches the list shows at most.
  static const limit = 50;

  @override
  ConsumerState<ExerciseSearchScreen> createState() =>
      _ExerciseSearchScreenState();
}

/// Whether [exercise] matches every word of [query], in its name or an alias, ignoring case.
bool exerciseMatches(Exercise exercise, String query) {
  final words = query.toLowerCase().split(RegExp(r'\s+'))
    ..removeWhere((w) => w.isEmpty);
  final names = [
    exercise.name,
    ...?exercise.aliases,
  ].map((n) => n.toLowerCase());
  return names.any((n) => words.every(n.contains));
}

class _ExerciseSearchScreenState extends ConsumerState<ExerciseSearchScreen> {
  final _query = TextEditingController();

  @override
  void initState() {
    super.initState();
    _query.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  void _pick(ExerciseChoice choice) => Navigator.of(context).pop(choice);

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final given = widget.exercises;
    final AsyncValue<List<Exercise>> value = given != null
        ? AsyncData(given)
        : ref.watch(exercisesProvider);
    final query = _query.text.trim();
    return PulsePage(
      back: widget.back,
      onBack: () => Navigator.of(context).maybePop(),
      title: widget.catalogueOnly ? 'Same as' : 'Add exercise',
      lede: widget.catalogueOnly
          ? 'Pick the exercise Pulse knows that works the same muscles.'
          : 'Pick it from what Pulse knows, or add it as your program names it.',
      children: [
        PulseTextField(
          label: 'Search',
          controller: _query,
          autofocus: true,
          textInputAction: TextInputAction.search,
          textCapitalization: TextCapitalization.sentences,
        ),
        switch (value) {
          AsyncData(:final value) => _results(context, value, query),
          AsyncError(:final error) => PulseBanner.error(
            title: "Couldn't load the exercises",
            message: problemMessage(error),
          ),
          _ => Center(
            child: SizedBox.square(
              dimension: PulseSpacing.space5,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: colors.inkMuted,
              ),
            ),
          ),
        },
      ],
    );
  }

  Widget _results(BuildContext context, List<Exercise> all, String query) {
    final colors = context.pulseColors;
    final matches = [
      for (final e in all)
        if ((!widget.catalogueOnly || e.source == ExerciseSource.catalogue) &&
            exerciseMatches(e, query))
          e,
    ];
    final exact = matches.any(
      (e) => e.name.toLowerCase() == query.toLowerCase(),
    );
    final offerNew = !widget.catalogueOnly && query.isNotEmpty && !exact;
    if (matches.isEmpty && !offerNew) {
      return Text(
        'Nothing Pulse knows matches "$query".',
        style: PulseTextStyle.body.style.copyWith(color: colors.inkMuted),
      );
    }
    return PulseListCard(
      children: [
        if (offerNew)
          PulseRow(
            onTap: () => _pick(NewExercise(query)),
            semanticLabel: 'Add $query',
            children: [
              const PulseIconTile(PulseIcon.plus),
              Expanded(
                child: PulseRowText(
                  title: 'Add “$query”',
                  lines: const [
                    ("Pulse doesn't know it yet: map its muscles next", null),
                  ],
                ),
              ),
            ],
          ),
        for (final e in matches.take(ExerciseSearchScreen.limit))
          PulseRow(
            onTap: () => _pick(PickedExercise(e)),
            semanticLabel: e.name,
            children: [
              Expanded(
                child: PulseRowText(
                  title: e.name,
                  lines: [(musclesLine(e.muscles), null)],
                ),
              ),
              const PulseChevron(),
            ],
          ),
      ],
    );
  }
}
