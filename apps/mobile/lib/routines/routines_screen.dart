import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../auth/auth.dart' show clockProvider;
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'muscles.dart';
import 'routes.dart';
import 'routines_data.dart';
import 'routines_widgets.dart';

/// Where the routines sit in the user's program: the rotation in order, the one due next, and when each was last
/// done.
class RoutinesRotation {
  const RoutinesRotation({
    required this.program,
    this.next,
    this.lastDone = const {},
  });

  /// The server's list, worded on [now].
  factory RoutinesRotation.of(RoutineList list, DateTime now) =>
      RoutinesRotation(
        program: [for (final r in rotationOf(list.routines)) r.id],
        next: list.nextRoutineId,
        lastDone: {
          for (final r in list.routines)
            if (r.lastDoneOn case final date?) r.id: lastDoneWords(date, now),
        },
      );

  /// The ids of the routines in the rotation, in order.
  final List<String> program;

  /// The id of the routine due next.
  final String? next;

  /// When each routine was last done, as the list says it ("3 days ago", "Wednesday"), by id.
  final Map<String, String> lastDone;
}

/// Routines (the routines card): the routines copied from the user's MacroFactor program, the exercises still to map,
/// and adding a routine. A routine opens its editor.
class RoutinesScreen extends ConsumerWidget {
  const RoutinesScreen({
    super.key,
    this.back = 'Train',
    this.routines,
    this.rotation,
  });

  /// The back link's label: the screen this one was opened from.
  final String back;

  /// The routines to show instead of the server's, with [rotation].
  final List<Routine>? routines;

  final RoutinesRotation? rotation;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final given = routines;
    final AsyncValue<(List<Routine>, RoutinesRotation?)> value = given != null
        ? AsyncData((given, rotation))
        : ref
              .watch(routineListProvider)
              .whenData(
                (list) => (
                  list.routines,
                  RoutinesRotation.of(list, ref.read(clockProvider)()),
                ),
              );
    return PulsePage(
      back: back,
      onBack: () => goBack(context, '/'),
      title: 'Routines',
      lede:
          "The routines from your MacroFactor program. A strength session whose title matches a routine's name "
          'links to it by itself.',
      children: switch (value) {
        AsyncData(value: (final list, _)) when list.isEmpty => [
          _Empty(onAdd: () => _open(context, RoutineRoutes.create)),
        ],
        AsyncData(value: (final list, final rotation)) => _list(
          context,
          list,
          rotation,
        ),
        AsyncError(:final error) => [
          PulseBanner.error(
            title: "Couldn't load your routines",
            message: problemMessage(error),
          ),
          PulseButton(
            label: 'Try again',
            kind: PulseButtonKind.secondary,
            onPressed: () => ref.invalidate(routineListProvider),
          ),
        ],
        _ => [
          Center(
            child: SizedBox.square(
              dimension: PulseSpacing.space5,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: context.pulseColors.inkMuted,
              ),
            ),
          ),
        ],
      },
    );
  }

  List<Widget> _list(
    BuildContext context,
    List<Routine> routines,
    RoutinesRotation? rotation,
  ) {
    final colors = context.pulseColors;
    final unmapped = unmappedExercises(routines);
    final byId = {for (final r in routines) r.id: r};
    final program = rotation == null
        ? const <Routine>[]
        : [for (final id in rotation.program) ?byId[id]];
    final others = [
      for (final r in routines)
        if (!program.contains(r)) r,
    ];
    Widget card(List<Routine> list) => PulseListCard(
      children: [
        for (final r in list)
          _RoutineRow(
            routine: r,
            next: rotation?.next == r.id,
            lastDone: rotation?.lastDone[r.id],
            onTap: () => _open(context, RoutineRoutes.edit(r.id)),
          ),
      ],
    );
    return [
      if (unmapped.isNotEmpty)
        PulseBanner(
          title: unmappedTitle(unmapped.length),
          message: unmappedMessage(unmapped),
          color: (c) => c.fuelSoft,
          leading: Padding(
            padding: const EdgeInsets.only(top: 1),
            child: PulseIconView(
              PulseIcon.alert,
              size: 20,
              color: colors.stateMid,
            ),
          ),
        ),
      // Without a rotation, every routine in one card.
      if (program.isEmpty)
        card(others)
      else ...[
        PulseSection(title: 'Program · in rotation', child: card(program)),
        if (others.isNotEmpty)
          PulseSection(title: 'Other routines', child: card(others)),
      ],
      PulseButton(
        label: 'Add a routine',
        icon: PulseIcon.plus,
        kind: PulseButtonKind.secondary,
        onPressed: () => _open(context, RoutineRoutes.create),
      ),
    ];
  }

  static void _open(BuildContext context, String location) =>
      GoRouter.maybeOf(context)?.push(location);
}

/// An exercise no routine's muscles cover yet, with the routines that name it.
typedef UnmappedInRoutines = ({String name, List<String> routines});

/// The routines' exercises that aren't mapped to muscles, once per name (ignoring case), in the routines' order.
List<UnmappedInRoutines> unmappedExercises(List<Routine> routines) {
  final found = <String, UnmappedInRoutines>{};
  for (final r in routines) {
    for (final e in r.exercises) {
      if (e.mapped) continue;
      final entry = found.putIfAbsent(
        e.name.toLowerCase(),
        () => (name: e.name, routines: <String>[]),
      );
      if (!entry.routines.contains(r.name)) entry.routines.add(r.name);
    }
  }
  return found.values.toList();
}

/// The banner's title: "1 exercise has no muscles yet".
String unmappedTitle(int count) => count == 1
    ? '1 exercise has no muscles yet'
    : '$count exercises have no muscles yet';

/// The banner's message: where each exercise is, and why it matters.
String unmappedMessage(List<UnmappedInRoutines> unmapped) {
  final where = joinWords([
    for (final e in unmapped) '${e.name} in ${joinWords(e.routines)}',
  ]);
  return unmapped.length == 1
      ? "$where. Until it's mapped, its sets don't count toward readiness."
      : "$where. Until they're mapped, their sets don't count toward readiness.";
}

/// A routine's second line: "5 exercises · 50 min · 3 days ago".
String routineSummary(Routine routine, {String? lastDone}) {
  final count = routine.exercises.length;
  return [
    count == 1 ? '1 exercise' : '$count exercises',
    if (routine.usualMinutes case final minutes?) '$minutes min',
    ?lastDone,
  ].join(' · ');
}

/// The muscles a routine mostly trains: "Chest · Front delts · Triceps".
String routineMuscles(Routine routine) {
  final muscles = mainMuscles([
    for (final e in routine.exercises) (sets: e.sets, muscles: e.muscles),
  ]);
  return muscles.isEmpty
      ? 'No muscles mapped yet'
      : muscles.map(muscleName).join(' · ');
}

class _RoutineRow extends StatelessWidget {
  const _RoutineRow({
    required this.routine,
    required this.next,
    required this.lastDone,
    required this.onTap,
  });

  final Routine routine;
  final bool next;
  final String? lastDone;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final toMap = routine.exercises.where((e) => !e.mapped).length;
    return PulseRow(
      onTap: onTap,
      children: [
        const RoutineIcon(),
        Expanded(
          child: PulseRowText(
            title: routine.name,
            badges: [
              if (next)
                PulseBadge('Next', ink: colors.muscle, fill: colors.muscleSoft),
              if (toMap > 0)
                PulseBadge(
                  '$toMap to map',
                  ink: colors.stateMid,
                  fill: colors.fuelSoft,
                ),
            ],
            lines: [
              (routineSummary(routine, lastDone: lastDone), null),
              (routineMuscles(routine), null),
            ],
          ),
        ),
        const PulseChevron(),
      ],
    );
  }
}

/// A routine's icon: the dumbbell in `muscle` on a 40-point `muscle-soft` tile.
class RoutineIcon extends StatelessWidget {
  const RoutineIcon({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Container(
      width: 40,
      height: 40,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: colors.muscleSoft,
        borderRadius: BorderRadius.circular(12),
      ),
      child: PulseIconView(PulseIcon.train, size: 20, color: colors.muscle),
    );
  }
}

class _Empty extends StatelessWidget {
  const _Empty({required this.onAdd});

  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      padding: const EdgeInsets.all(PulseSpacing.space5),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const RoutineIcon(),
          const SizedBox(height: PulseSpacing.space3),
          Text(
            'No routines yet',
            style: PulseTextStyle.bodyL.style.copyWith(
              height: 22 / 17,
              fontWeight: FontWeight.w600,
              fontVariations: const [FontVariation('wght', 600)],
              color: colors.ink,
            ),
          ),
          const SizedBox(height: PulseSpacing.space1),
          Text(
            'Add the routines you lift in MacroFactor Workouts: their exercises and template sets. Then each '
            'strength session counts toward muscle readiness with one tap.',
            style: PulseTextStyle.body.style.copyWith(color: colors.inkMuted),
          ),
          const SizedBox(height: PulseSpacing.space3),
          PulseButton(
            label: 'Add your first routine',
            icon: PulseIcon.plus,
            onPressed: onAdd,
          ),
        ],
      ),
    );
  }
}
