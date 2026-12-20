import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../routines/routines_data.dart' show problemMessage;
import '../scores/score_routes.dart';
import '../scores/score_widgets.dart' show paintText;
import '../settings/routes.dart';
import '../theme/pulse_theme.dart';
import '../train/train_routes.dart';
import '../train/train_screen.dart' show numStyle, sansStyle;
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'endurance_view.dart';
import 'workout_data.dart';
import 'workout_view.dart';

part 'endurance_screen.dart';

/// A workout's detail, loaded from the server: [id] is the workout's id, [date] the day of Strain it was opened from.
class WorkoutRoute extends ConsumerWidget {
  const WorkoutRoute({super.key, required this.id, this.date});

  final String id;
  final String? date;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final key = (id: id, date: date);
    final value = ref.watch(workoutProvider(key));
    Future<void> refresh() async {
      ref.invalidate(workoutProvider(key));
      await ref.read(workoutProvider(key).future).then((_) {}, onError: (_) {});
    }

    void back() => goBack(context, ScoreRoutes.on(ScoreRoutes.strain, date));
    if (value.value case final EnduranceView view) {
      return EnduranceScreen(
        view: view,
        onBack: back,
        onRefresh: refresh,
        onZones: () => context.push(SettingsRoutes.zones),
      );
    }
    return WorkoutScreen(
      view: switch (value.value) {
        final WorkoutView view => view,
        _ => null,
      },
      error: value.hasError && !value.isLoading ? value.error : null,
      onRetry: () => ref.invalidate(workoutProvider(key)),
      onBack: back,
      onRefresh: refresh,
      onPickRoutine: (session) => context.push(TrainRoutes.log(session)),
      onZones: () => context.push(SettingsRoutes.zones),
    );
  }
}

/// A strength, walk or hike, swim or other workout (the strength-detail, walk-detail, swim-detail and other-detail
/// cards), built from [view]: its title, sources and time, the route, its figures, then each section it has. With no
/// [view] it shows [error] or a spinner.
class WorkoutScreen extends StatelessWidget {
  const WorkoutScreen({
    super.key,
    required this.view,
    this.error,
    this.onRetry,
    this.onRefresh,
    this.onBack,
    this.onPickRoutine,
    this.onZones,
    this.onEffort,
    this.onActivityType,
    this.mapBackdrop,
  });

  final WorkoutView? view;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;
  final VoidCallback? onBack;

  /// Opens Log a routine for the strength session, by its id: Change and Pick a routine.
  final ValueChanged<String>? onPickRoutine;

  /// Opens the training zones, from the zones' link.
  final VoidCallback? onZones;

  /// Sets the perceived effort of a session without heart rate; without it the scale isn't shown.
  final ValueChanged<int>? onEffort;

  /// Opens the activity types; without it the row has no chevron.
  final VoidCallback? onActivityType;

  /// What the route is drawn over: map tiles. Without it, a plain `surface-2` ground.
  final Widget? mapBackdrop;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final padding = MediaQuery.paddingOf(context);
    final view = this.view;
    final error = this.error;
    final content = <Widget>[
      _Header(
        title: view?.title ?? 'Workout',
        sources: view?.sources,
        meta: view?.meta,
        onBack: onBack ?? () => goBack(context, ScoreRoutes.strain),
      ),
      if (view != null)
        ..._content(context, view)
      else if (error != null) ...[
        PulseBanner.error(
          title: "Couldn't load this workout",
          message: problemMessage(error),
        ),
        PulseButton(
          label: 'Try again',
          kind: PulseButtonKind.secondary,
          onPressed: onRetry,
        ),
      ] else
        Center(
          child: SizedBox.square(
            dimension: PulseSpacing.space5,
            child: CircularProgressIndicator(
              strokeWidth: 2,
              color: colors.inkMuted,
            ),
          ),
        ),
    ];
    Widget scroll = SingleChildScrollView(
      physics: const AlwaysScrollableScrollPhysics(),
      padding: EdgeInsets.fromLTRB(
        PulseSpacing.space4,
        math.max(48, padding.top + PulseSpacing.space2),
        PulseSpacing.space4,
        PulseSpacing.space8 + padding.bottom,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (i, child) in content.indexed) ...[
            if (i > 0) const SizedBox(height: PulseSpacing.space6),
            child,
          ],
        ],
      ),
    );
    if (onRefresh case final onRefresh?) {
      scroll = RefreshIndicator(
        onRefresh: onRefresh,
        color: colors.ink,
        backgroundColor: colors.surface1,
        child: scroll,
      );
    }
    return Scaffold(body: scroll);
  }

  List<Widget> _content(BuildContext context, WorkoutView view) {
    final colors = context.pulseColors;
    final strength = view.strength;
    final effort = view.effort;
    final type = view.activityType;
    return [
      if (view.map case final map?) _RouteMap(map: map, backdrop: mapBackdrop),
      if (view.stats.isNotEmpty) _Stats(tiles: view.stats),
      if (strength != null) ...[
        if (strength.routine == null)
          _PickRoutine(
            note: strength.pickNote,
            onPick: _pick(strength.sessionId),
          )
        else ...[
          _RoutineRow(
            name: strength.routine!,
            note: strength.linkNote,
            onChange: _pick(strength.sessionId),
          ),
          if (strength.exercises.isNotEmpty) _SetsCard(strength: strength),
          if (strength.muscles.isNotEmpty) _MuscleLoadCard(strength: strength),
        ],
      ],
      if (view.swimSets case final sets?) _SwimSetsCard(sets: sets),
      if (view.blocks.isNotEmpty)
        _ChartsCard(blocks: view.blocks, onZones: onZones),
      if (view.splits case final splits?) _SplitsCard(splits: splits),
      if (view.heartRateNote case final note?)
        _Card(
          children: [
            _HeaderRow(
              title: 'Heart rate',
              trailing: Text(
                note.summary,
                style: numStyle(colors.inkMuted, size: 13),
              ),
            ),
            _Note(note.note),
          ],
        ),
      if (view.cardioMuscles case final muscles?)
        _CardioMusclesCard(muscles: muscles),
      if (effort != null && onEffort != null)
        _EffortCard(effort: effort, onEffort: onEffort!),
      if (view.load case final load?) _LoadCard(load: load),
      if (type != null) _ActivityTypeRow(type: type, onTap: onActivityType),
    ];
  }

  VoidCallback? _pick(String session) => switch (onPickRoutine) {
    final pick? => () => pick(session),
    null => null,
  };
}

// --- Pieces ----------------------------------------------------------------------------------------------------------

/// The back link to Strain with the sources at the right, then the title 4 points under.
class _Header extends StatelessWidget {
  const _Header({
    required this.title,
    required this.sources,
    required this.meta,
    required this.onBack,
  });

  final String title;
  final String? sources;

  /// The day and time, 8 points under the title.
  final String? meta;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final sources = this.sources;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 44),
          child: Row(
            children: [
              BackLink(label: 'Strain', onTap: onBack),
              const SizedBox(width: PulseSpacing.space3),
              if (sources != null && sources.isNotEmpty)
                Expanded(
                  child: Semantics(
                    label: 'From $sources',
                    excludeSemantics: true,
                    child: Row(
                      mainAxisAlignment: MainAxisAlignment.end,
                      children: [
                        PulseIconView(
                          PulseIcon.sync,
                          size: 16,
                          color: colors.inkMuted,
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            sources,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: sansStyle(colors.inkMuted, size: 12),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        ),
        const SizedBox(height: PulseSpacing.space1),
        Semantics(
          header: true,
          child: Text(
            title,
            style: PulseTextStyle.titleL.style.copyWith(color: colors.ink),
          ),
        ),
        if (meta case final meta?) ...[
          const SizedBox(height: PulseSpacing.space2),
          Text(meta, style: sansStyle(colors.inkMuted, size: 14)),
        ],
      ],
    );
  }
}

/// A card of the workout screens: `surface-1`, 22-point corners, [children] 12 points apart, 16 points in.
class _Card extends StatelessWidget {
  const _Card({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => PulseCard(
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, child) in children.indexed) ...[
          if (i > 0) const SizedBox(height: PulseSpacing.space3),
          child,
        ],
      ],
    ),
  );
}

/// A card's overline with [trailing] at the right.
class _HeaderRow extends StatelessWidget {
  const _HeaderRow({required this.title, this.trailing});

  final String title;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Expanded(child: PulseOverline(title)),
      ?trailing,
    ],
  );
}

/// A 13-point note in `ink-muted`.
class _Note extends StatelessWidget {
  const _Note(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: sansStyle(context.pulseColors.inkMuted, size: 13, height: 18),
  );
}

/// A 1-point `line` hairline.
class _Hairline extends StatelessWidget {
  const _Hairline();

  @override
  Widget build(BuildContext context) =>
      Container(height: 1, color: context.pulseColors.line);
}

/// A table's column headings: 11 points, semibold, spaced, in `ink-faint`.
TextStyle _headingStyle(PulseColors colors) => sansStyle(
  colors.inkFaint,
  size: 11,
  weight: 600,
).copyWith(letterSpacing: 0.66);

Color _toneColor(PulseColors colors, Tone tone) => switch (tone) {
  Tone.high => colors.stateHigh,
  Tone.mid => colors.stateMid,
  Tone.low => colors.stateLow,
};

/// The route on the map: a 358 × 220 card, the route in a 4-point line and the start in `recovery`.
class _RouteMap extends StatelessWidget {
  const _RouteMap({required this.map, required this.backdrop});

  final RouteMapView map;
  final Widget? backdrop;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      image: true,
      label: 'Route map',
      excludeSemantics: true,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PulseRadius.lg),
        child: AspectRatio(
          aspectRatio: 358 / 220,
          child: Stack(
            fit: StackFit.expand,
            children: [
              backdrop ?? ColoredBox(color: colors.surface2),
              CustomPaint(
                painter: _RoutePainter(
                  points: map.points,
                  line: backdrop == null ? colors.ink : _mapRoute,
                  start: colors.recovery,
                  ring: colors.bg,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The route over map tiles: the light line the map's own style draws, in either theme.
const _mapRoute = Color(0xFFE9ECE8);

class _RoutePainter extends CustomPainter {
  _RoutePainter({
    required this.points,
    required this.line,
    required this.start,
    required this.ring,
  });

  final List<Offset> points;
  final Color line;
  final Color start;
  final Color ring;

  @override
  void paint(Canvas canvas, Size size) {
    if (points.isEmpty) return;
    Offset at(Offset p) => Offset(p.dx * size.width, p.dy * size.height);
    if (points.length > 1) {
      canvas.drawPath(
        Path()..addPolygon([for (final p in points) at(p)], false),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 4
          ..strokeCap = StrokeCap.round
          ..strokeJoin = StrokeJoin.round
          ..color = line,
      );
    }
    final first = at(points.first);
    canvas
      ..drawCircle(first, 7, Paint()..color = start)
      ..drawCircle(
        first,
        7,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.5
          ..color = ring,
      );
  }

  @override
  bool shouldRepaint(_RoutePainter old) =>
      old.points != points ||
      old.line != line ||
      old.start != start ||
      old.ring != ring;
}

/// The figures: three columns 8 points apart, each a 14-point-cornered tile.
class _Stats extends StatelessWidget {
  const _Stats({required this.tiles});

  final List<StatTile> tiles;

  @override
  Widget build(BuildContext context) {
    final rows = <List<StatTile>>[
      for (var i = 0; i < tiles.length; i += 3)
        tiles.sublist(i, math.min(i + 3, tiles.length)),
    ];
    return Column(
      children: [
        for (final (r, row) in rows.indexed) ...[
          if (r > 0) const SizedBox(height: PulseSpacing.space2),
          Row(
            children: [
              for (var i = 0; i < 3; i++) ...[
                if (i > 0) const SizedBox(width: PulseSpacing.space2),
                Expanded(
                  child: i < row.length
                      ? _StatTileView(tile: row[i])
                      : const SizedBox(),
                ),
              ],
            ],
          ),
        ],
      ],
    );
  }
}

class _StatTileView extends StatelessWidget {
  const _StatTileView({required this.tile});

  final StatTile tile;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      label: '${tile.value} ${tile.label}',
      excludeSemantics: true,
      child: PulseCard(
        radius: PulseRadius.md,
        padding: const EdgeInsets.all(PulseSpacing.space3),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              tile.value,
              maxLines: 1,
              style: numStyle(
                tile.strain ? colors.strain : colors.ink,
                size: 20,
                height: 24,
                semibold: true,
              ),
            ),
            Text(
              tile.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: sansStyle(colors.inkMuted, size: 12),
            ),
          ],
        ),
      ),
    );
  }
}

/// "Which routine was it?": the prompt on a strength session with no routine, and Pick a routine.
class _PickRoutine extends StatelessWidget {
  const _PickRoutine({required this.note, required this.onPick});

  final String? note;
  final VoidCallback? onPick;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = this.note;
    return Container(
      padding: const EdgeInsets.all(PulseSpacing.space4),
      decoration: BoxDecoration(
        color: colors.muscleSoft,
        borderRadius: BorderRadius.circular(PulseRadius.lg),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Padding(
                padding: const EdgeInsets.only(top: 1),
                child: PulseIconView(
                  PulseIcon.train,
                  size: 20,
                  color: colors.muscle,
                ),
              ),
              const SizedBox(width: PulseSpacing.space3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Which routine was it?',
                      style: sansStyle(colors.ink, weight: 600),
                    ),
                    if (note != null) ...[
                      const SizedBox(height: 2),
                      Text(
                        note,
                        style: sansStyle(colors.inkMuted, size: 13, height: 18),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: PulseSpacing.space3),
          Semantics(
            button: true,
            enabled: onPick != null,
            excludeSemantics: true,
            label: 'Pick a routine',
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: onPick,
              child: Container(
                height: 52,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: colors.muscle,
                  borderRadius: BorderRadius.circular(PulseRadius.pill),
                ),
                child: Text(
                  'Pick a routine',
                  style: sansStyle(colors.onAccent, size: 16, weight: 600),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// The routine the session was, with how it was linked and Change.
class _RoutineRow extends StatelessWidget {
  const _RoutineRow({
    required this.name,
    required this.note,
    required this.onChange,
  });

  final String name;
  final String? note;
  final VoidCallback? onChange;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = this.note;
    return PulseCard(
      padding: const EdgeInsets.symmetric(horizontal: PulseSpacing.space4),
      child: PulseRow(
        children: [
          Container(
            width: 40,
            height: 40,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: colors.muscleSoft,
              borderRadius: BorderRadius.circular(12),
            ),
            child: PulseIconView(
              PulseIcon.train,
              size: 20,
              color: colors.muscle,
            ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Routine · $name',
                  style: sansStyle(colors.ink, weight: 600),
                ),
                if (note != null)
                  Text(
                    note,
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
              ],
            ),
          ),
          if (onChange case final onChange?)
            Semantics(
              button: true,
              label: 'Change the routine',
              excludeSemantics: true,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: onChange,
                child: Text(
                  'Change',
                  style: sansStyle(colors.inkMuted, size: 14, weight: 600),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// The session's sets: each exercise from the template or the Workout Log, with a note under them.
class _SetsCard extends StatelessWidget {
  const _SetsCard({required this.strength});

  final StrengthView strength;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = strength.setsNote;
    return _Card(
      children: [
        _HeaderRow(
          title: 'Sets',
          trailing: strength.imported
              ? PulseBadge(
                  'From your Workout Log',
                  ink: colors.recovery,
                  fill: colors.recoverySoft,
                )
              : PulseBadge(
                  'From the template',
                  ink: colors.stateMid,
                  fill: colors.fuelSoft,
                ),
        ),
        for (final (i, e) in strength.exercises.indexed)
          Container(
            padding: const EdgeInsets.only(top: 10),
            decoration: BoxDecoration(
              border: Border(
                top: BorderSide(
                  color: i == 0 ? Colors.transparent : colors.line,
                ),
              ),
            ),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        e.name,
                        style: sansStyle(colors.ink, size: 14, weight: 600),
                      ),
                      Text(
                        e.detail,
                        style: numStyle(colors.inkMuted, size: 13, height: 18)
                            .copyWith(
                              fontWeight: FontWeight.w400,
                              fontVariations: const [
                                FontVariation('wght', 400),
                              ],
                            ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: PulseSpacing.space3),
                Text(e.sets, style: numStyle(colors.ink, semibold: true)),
              ],
            ),
          ),
        if (note != null)
          Container(
            padding: const EdgeInsets.only(top: 10),
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: colors.line)),
            ),
            child: _Note(note),
          ),
      ],
    );
  }
}

/// The muscles the session loaded: readiness now on a bar (with the template's range shaded) and the hard sets.
class _MuscleLoadCard extends StatelessWidget {
  const _MuscleLoadCard({required this.strength});

  final StrengthView strength;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = strength.musclesNote;
    final heading = _headingStyle(colors);
    Widget columns(Widget a, Widget b, Widget c) => Row(
      children: [
        SizedBox(width: 96, child: a),
        const SizedBox(width: 10),
        Expanded(child: b),
        const SizedBox(width: 10),
        SizedBox(width: 72, child: c),
      ],
    );
    return _Card(
      children: [
        _HeaderRow(
          title: 'Muscle load',
          trailing: strength.imported
              ? null
              : PulseBadge(
                  'Estimated',
                  ink: colors.stateMid,
                  fill: colors.fuelSoft,
                ),
        ),
        ExcludeSemantics(
          child: columns(
            Text('MUSCLE', style: heading),
            Text('READINESS NOW', style: heading),
            Text('HARD SETS', textAlign: TextAlign.right, style: heading),
          ),
        ),
        for (final m in strength.muscles)
          Semantics(
            label: '${m.name}: readiness ${m.readiness}%, ${m.sets} hard sets',
            excludeSemantics: true,
            child: columns(
              Text(
                m.name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: sansStyle(colors.ink, size: 13, weight: 600),
              ),
              _ReadinessBar(muscle: m),
              Text.rich(
                TextSpan(
                  children: [
                    TextSpan(
                      text: '${m.readiness}%',
                      style: TextStyle(color: _toneColor(colors, m.tone)),
                    ),
                    TextSpan(text: ' · ${m.sets}'),
                  ],
                ),
                textAlign: TextAlign.right,
                maxLines: 1,
                style: numStyle(colors.ink, size: 13),
              ),
            ),
          ),
        if (note != null) _Note(note),
      ],
    );
  }
}

/// A muscle's readiness: a 10-point track, the range shaded at 35% and a 4-point mark at the estimate.
class _ReadinessBar extends StatelessWidget {
  const _ReadinessBar({required this.muscle});

  final MuscleLoadView muscle;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final color = _toneColor(colors, muscle.tone);
    return LayoutBuilder(
      builder: (context, constraints) {
        final w = constraints.maxWidth;
        final low = muscle.low;
        final high = muscle.high;
        return SizedBox(
          height: 10,
          child: Stack(
            clipBehavior: Clip.none,
            children: [
              Positioned.fill(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: colors.surface2,
                    borderRadius: BorderRadius.circular(PulseRadius.pill),
                  ),
                ),
              ),
              if (low != null && high != null && high > low)
                Positioned(
                  left: w * low / 100,
                  width: w * (high - low) / 100,
                  top: 0,
                  bottom: 0,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: color.withValues(alpha: 0.35),
                      borderRadius: BorderRadius.circular(PulseRadius.pill),
                    ),
                  ),
                ),
              Positioned(
                left: w * muscle.readiness / 100 - 2,
                width: 4,
                top: -3,
                bottom: -3,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: color,
                    borderRadius: BorderRadius.circular(2),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

/// A pool swim's sets: each with its time, pace per 100 and SWOLF, the fastest pace in `strain`.
class _SwimSetsCard extends StatelessWidget {
  const _SwimSetsCard({required this.sets});

  final SwimSetsView sets;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final heading = _headingStyle(colors);
    final note = sets.note;
    Widget columns(Widget a, Widget b, Widget c, Widget d) => Row(
      children: [
        Expanded(child: a),
        const SizedBox(width: PulseSpacing.space2),
        SizedBox(width: 64, child: b),
        const SizedBox(width: PulseSpacing.space2),
        SizedBox(width: 64, child: c),
        const SizedBox(width: PulseSpacing.space2),
        SizedBox(width: 44, child: d),
      ],
    );
    return _Card(
      children: [
        _HeaderRow(
          title: 'Sets',
          trailing: note == null
              ? null
              : Text(note, style: sansStyle(colors.inkMuted, size: 12)),
        ),
        ExcludeSemantics(
          child: columns(
            Text('SET', style: heading),
            Text('TIME', textAlign: TextAlign.right, style: heading),
            Text('/100 M', textAlign: TextAlign.right, style: heading),
            Text('SWOLF', textAlign: TextAlign.right, style: heading),
          ),
        ),
        for (final (i, s) in sets.rows.indexed)
          Container(
            padding: const EdgeInsets.only(top: 10),
            decoration: BoxDecoration(
              border: Border(
                top: BorderSide(
                  color: i == 0 ? Colors.transparent : colors.line,
                ),
              ),
            ),
            child: columns(
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    s.name,
                    style: sansStyle(colors.ink, size: 14, weight: 600),
                  ),
                  Text(
                    s.detail,
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
                ],
              ),
              Text(
                s.time,
                textAlign: TextAlign.right,
                style: numStyle(colors.ink, size: 14),
              ),
              Text(
                s.pace,
                textAlign: TextAlign.right,
                style: numStyle(
                  s.fastest ? colors.strain : colors.inkMuted,
                  size: 14,
                  semibold: true,
                ),
              ),
              Text(
                s.swolf,
                textAlign: TextAlign.right,
                style: numStyle(colors.inkMuted, size: 14),
              ),
            ),
          ),
      ],
    );
  }
}

/// The charts card: each chart and the time in zones under its overline, a hairline between them.
class _ChartsCard extends StatelessWidget {
  const _ChartsCard({required this.blocks, required this.onZones});

  final List<WorkoutBlock> blocks;
  final VoidCallback? onZones;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return _Card(
      children: [
        for (final (i, block) in blocks.indexed) ...[
          if (i > 0) const _Hairline(),
          ...switch (block) {
            ChartBlock(:final title, :final note, :final chart) => [
              _HeaderRow(
                title: title,
                trailing: note == null
                    ? null
                    : Text(note, style: numStyle(colors.inkMuted, size: 13)),
              ),
              _WorkoutChart(chart: chart, label: title),
            ],
            ZonesBlock(:final title, :final link, :final rows) => [
              _HeaderRow(
                title: title,
                trailing: link == null
                    ? null
                    : Semantics(
                        button: onZones != null,
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTap: onZones,
                          child: Text(
                            link,
                            style: sansStyle(colors.inkMuted, size: 13),
                          ),
                        ),
                      ),
              ),
              for (final row in rows) _ZoneRow(row: row),
            ],
          },
        ],
      ],
    );
  }
}

/// A [ChartView] at the card's width.
class _WorkoutChart extends StatelessWidget {
  const _WorkoutChart({required this.chart, required this.label});

  final ChartView chart;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      label: '$label chart, ${chart.start} to ${chart.end}',
      excludeSemantics: true,
      child: SizedBox(
        height: chart.height,
        child: CustomPaint(
          painter: _ChartPainter(
            chart: chart,
            colors: colors,
            textScaler: MediaQuery.textScalerOf(context),
          ),
        ),
      ),
    );
  }
}

class _ChartPainter extends CustomPainter {
  _ChartPainter({
    required this.chart,
    required this.colors,
    required this.textScaler,
  });

  final ChartView chart;
  final PulseColors colors;
  final TextScaler textScaler;

  static const _left = 30.0;
  static const _top = 8.0;

  @override
  void paint(Canvas canvas, Size size) {
    final right = size.width;
    final bottom = size.height - 22;
    final span = chart.max - chart.min;
    double y(double v) =>
        span == 0 ? bottom : bottom - (v - chart.min) / span * (bottom - _top);
    Offset at(Offset p) => Offset(_left + p.dx * (right - _left), y(p.dy));
    final faint = sansStyle(colors.inkFaint, size: 11, height: 11);
    final grid = Paint()
      ..color = colors.line
      ..strokeWidth = 1;
    for (final tick in chart.ticks) {
      final ty = y(tick.value);
      canvas.drawLine(Offset(_left, ty), Offset(right, ty), grid);
      paintText(canvas, tick.label, faint, Offset(0, ty + 4), 0, textScaler);
    }
    paintText(
      canvas,
      chart.start,
      faint,
      Offset(_left, size.height - 2),
      0,
      textScaler,
    );
    paintText(
      canvas,
      chart.end,
      faint,
      Offset(right, size.height - 2),
      1,
      textScaler,
    );
    if (chart.area) {
      for (final stretch in chart.lines) {
        if (stretch.length < 2) continue;
        final area = Path()..moveTo(at(stretch.first).dx, bottom);
        for (final p in stretch) {
          final q = at(p);
          area.lineTo(q.dx, q.dy);
        }
        area
          ..lineTo(at(stretch.last).dx, bottom)
          ..close();
        canvas.drawPath(area, Paint()..color = colors.surface2);
      }
    }
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeJoin = StrokeJoin.round
      ..strokeCap = StrokeCap.round
      ..color = chart.strain ? colors.strain : colors.inkMuted;
    for (final stretch in chart.lines) {
      if (stretch.length == 1) {
        canvas.drawCircle(at(stretch.first), 1, Paint()..color = line.color);
      } else if (stretch.length > 1) {
        canvas.drawPath(
          Path()..addPolygon([for (final p in stretch) at(p)], false),
          line,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_ChartPainter old) =>
      old.chart != chart ||
      old.colors != colors ||
      old.textScaler != textScaler;
}

/// A zone's row: its number in its colour, the time in it as a bar with the range under it, and the time and share.
class _ZoneRow extends StatelessWidget {
  const _ZoneRow({required this.row});

  final ZoneRowView row;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final color = zoneColor(colors, row.number);
    return Semantics(
      label: 'Zone ${row.number}, ${row.range}: ${row.time}, ${row.percent}%',
      excludeSemantics: true,
      child: Row(
        children: [
          SizedBox(
            width: 30,
            child: Text(
              'Z${row.number}',
              style: sansStyle(color, size: 12, weight: 700),
            ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _Bar(share: row.percent / 100, color: color, height: 10),
                const SizedBox(height: 3),
                Text(
                  row.range,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: sansStyle(colors.inkFaint, size: 11),
                ),
              ],
            ),
          ),
          const SizedBox(width: 10),
          SizedBox(
            width: 92,
            child: Text.rich(
              TextSpan(
                children: [
                  TextSpan(text: '${row.time} '),
                  TextSpan(
                    text: '${row.percent}%',
                    style: TextStyle(
                      color: colors.inkFaint,
                      fontWeight: FontWeight.w500,
                      fontVariations: const [FontVariation('wght', 500)],
                    ),
                  ),
                ],
              ),
              textAlign: TextAlign.right,
              maxLines: 1,
              style: numStyle(colors.ink, size: 13, semibold: true),
            ),
          ),
        ],
      ),
    );
  }
}

/// Zone [number]'s colour, easiest to hardest: `ink-faint`, `recovery`, `fuel`, `strain`, `state-low`, and for
/// power's two above VO2max `muscle` and `fat`.
Color zoneColor(PulseColors colors, int number) => switch (number) {
  <= 1 => colors.inkFaint,
  2 => colors.recovery,
  3 => colors.fuel,
  4 => colors.strain,
  5 => colors.stateLow,
  6 => colors.muscle,
  _ => colors.fat,
};

/// A [height]-point `surface-2` track with pill ends, [share] of it filled in [color] from the left.
class _Bar extends StatelessWidget {
  const _Bar({required this.share, required this.color, required this.height});

  final double share;
  final Color color;
  final double height;

  @override
  Widget build(BuildContext context) => ClipRRect(
    borderRadius: BorderRadius.circular(PulseRadius.pill),
    child: Container(
      height: height,
      color: context.pulseColors.surface2,
      alignment: Alignment.centerLeft,
      child: FractionallySizedBox(
        widthFactor: share.clamp(0.0, 1.0),
        heightFactor: 1,
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: color,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
        ),
      ),
    ),
  );
}

/// The splits: each stretch's pace as a bar, its elevation change and heart rate.
class _SplitsCard extends StatelessWidget {
  const _SplitsCard({required this.splits});

  final SplitsView splits;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final heading = _headingStyle(colors);
    final note = splits.note;
    Widget columns(Widget a, Widget b, Widget c, Widget d) => Row(
      children: [
        SizedBox(width: 58, child: a),
        const SizedBox(width: PulseSpacing.space2),
        Expanded(child: b),
        const SizedBox(width: PulseSpacing.space2),
        SizedBox(width: 56, child: c),
        const SizedBox(width: PulseSpacing.space2),
        SizedBox(width: 40, child: d),
      ],
    );
    return _Card(
      children: [
        _HeaderRow(
          title: 'Splits',
          trailing: note == null
              ? null
              : Text(note, style: sansStyle(colors.inkMuted, size: 12)),
        ),
        ExcludeSemantics(
          child: columns(
            Text(splits.unit, style: heading),
            Text('PACE', style: heading),
            Text('ELEV', textAlign: TextAlign.right, style: heading),
            Text('HR', textAlign: TextAlign.right, style: heading),
          ),
        ),
        for (final s in splits.rows)
          Semantics(
            label:
                '${s.range}: pace ${s.pace}, elevation ${s.elevation}, heart rate ${s.heartRate}',
            excludeSemantics: true,
            child: columns(
              Text(s.range, style: numStyle(colors.inkMuted, size: 14)),
              Row(
                children: [
                  SizedBox(
                    width: 44,
                    child: Text(s.pace, style: numStyle(colors.ink, size: 14)),
                  ),
                  const SizedBox(width: PulseSpacing.space2),
                  Expanded(
                    child: _Bar(
                      share: s.share,
                      color: colors.inkMuted,
                      height: 8,
                    ),
                  ),
                ],
              ),
              Text(
                s.elevation,
                textAlign: TextAlign.right,
                style: numStyle(colors.inkMuted, size: 14),
              ),
              Text(
                s.heartRate,
                textAlign: TextAlign.right,
                style: numStyle(colors.ink, size: 14),
              ),
            ),
          ),
      ],
    );
  }
}

/// The muscles a cardio session loaded, by their readiness now.
class _CardioMusclesCard extends StatelessWidget {
  const _CardioMusclesCard({required this.muscles});

  final CardioMusclesView muscles;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = muscles.note;
    return _Card(
      children: [
        _HeaderRow(
          title: 'Muscle load',
          trailing: PulseBadge(
            'From cardio',
            ink: colors.inkMuted,
            fill: colors.surface2,
          ),
        ),
        for (final m in muscles.rows)
          Semantics(
            label: '${m.name}: readiness ${m.readiness}%',
            excludeSemantics: true,
            child: Row(
              children: [
                SizedBox(
                  width: 96,
                  child: Text(
                    m.name,
                    style: sansStyle(colors.ink, size: 13, weight: 600),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _Bar(
                    share: m.readiness / 100,
                    color: _toneColor(colors, m.tone),
                    height: 10,
                  ),
                ),
                const SizedBox(width: 10),
                SizedBox(
                  width: 44,
                  child: Text(
                    '${m.readiness}%',
                    textAlign: TextAlign.right,
                    style: numStyle(_toneColor(colors, m.tone), size: 13),
                  ),
                ),
              ],
            ),
          ),
        if (note != null) _Note(note),
      ],
    );
  }
}

/// "How hard was it?": the perceived effort from 1 to 10 of a session without heart rate.
class _EffortCard extends StatelessWidget {
  const _EffortCard({required this.effort, required this.onEffort});

  final EffortView effort;
  final ValueChanged<int> onEffort;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = effort.note;
    final labels = sansStyle(colors.inkMuted, size: 12);
    return _Card(
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('How hard was it?', style: sansStyle(colors.ink, weight: 600)),
            const SizedBox(height: 2),
            Text(
              'This session has no heart rate, so its load comes from its length and how hard it felt.',
              style: sansStyle(colors.inkMuted, size: 13, height: 18),
            ),
          ],
        ),
        Semantics(
          container: true,
          label: 'Perceived effort',
          child: Row(
            children: [
              for (var n = 1; n <= 10; n++) ...[
                if (n > 1) const SizedBox(width: PulseSpacing.space1),
                Expanded(
                  child: Semantics(
                    inMutuallyExclusiveGroup: true,
                    checked: n == effort.value,
                    button: true,
                    label: '$n',
                    excludeSemantics: true,
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: () => onEffort(n),
                      child: Container(
                        height: 44,
                        alignment: Alignment.center,
                        decoration: BoxDecoration(
                          color: n == effort.value
                              ? colors.ink
                              : colors.surface2,
                          borderRadius: BorderRadius.circular(10),
                        ),
                        child: Text(
                          '$n',
                          style: numStyle(
                            n == effort.value
                                ? colors.onAccent
                                : colors.inkMuted,
                            semibold: true,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
        ExcludeSemantics(
          child: Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text('Very easy', style: labels),
              Text('Moderate', style: labels),
              Text('All out', style: labels),
            ],
          ),
        ),
        Container(
          padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 14),
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
          ),
          child: Text.rich(
            TextSpan(
              children: [
                TextSpan(
                  text: '${effort.value} · ${effort.name}.',
                  style: sansStyle(colors.ink, size: 14, weight: 600),
                ),
                if (note != null)
                  TextSpan(
                    text: ' $note',
                    style: sansStyle(colors.inkMuted, size: 14),
                  ),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

/// The training stress and the strain the workout added, and what they came from.
class _LoadCard extends StatelessWidget {
  const _LoadCard({required this.load});

  final WorkoutLoadView load;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = load.note;
    final label = sansStyle(colors.ink, size: 14);
    return _Card(
      children: [
        const PulseOverline('Load'),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Expanded(child: Text('Training stress', style: label)),
            Text(
              load.tss,
              style: numStyle(colors.ink, size: 14, semibold: true),
            ),
          ],
        ),
        Container(
          padding: const EdgeInsets.only(top: 10),
          decoration: BoxDecoration(
            border: Border(top: BorderSide(color: colors.line)),
          ),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Expanded(child: Text("Added to today's strain", style: label)),
              Text(
                '+${load.strain}',
                style: numStyle(colors.strain, size: 14, semibold: true),
              ),
            ],
          ),
        ),
        if (note != null) _Note(note),
      ],
    );
  }
}

/// The activity type, which sets the muscles it loads and how it's scored.
class _ActivityTypeRow extends StatelessWidget {
  const _ActivityTypeRow({required this.type, required this.onTap});

  final String type;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseListCard(
      children: [
        PulseRow(
          onTap: onTap,
          semanticLabel: 'Activity type, $type',
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Activity type',
                    style: sansStyle(colors.ink, weight: 600),
                  ),
                  Text(
                    "Sets which muscles it loads and how it's scored",
                    style: sansStyle(colors.inkMuted, size: 13, height: 18),
                  ),
                ],
              ),
            ),
            Text(type, style: sansStyle(colors.inkMuted)),
            if (onTap != null) const PulseChevron(),
          ],
        ),
      ],
    );
  }
}
