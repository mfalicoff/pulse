import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../auth/auth.dart';
import '../offline/write_queue.dart';
import '../routines/routes.dart';
import '../routines/routines_data.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../time_zone.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'train_data.dart';
import 'train_routes.dart';
import 'train_screen.dart';

/// Log a routine for a strength session, loading it from the server.
class LogRoutineRoute extends ConsumerWidget {
  const LogRoutineRoute({super.key, this.sessionId});

  /// The session to log; the latest one without a routine when null.
  final String? sessionId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final value = ref.watch(logRoutineProvider(sessionId));
    void back() => goBack(context, TrainRoutes.train);
    return switch (value) {
      AsyncData(:final value?) => LogRoutineScreen(
        view: value,
        onBack: back,
        onLog: (option) async {
          await ref
              .read(writeQueueProvider)
              .enqueue(
                'PUT',
                '/api/v1/strength-sessions/${Uri.encodeComponent(value.sessionId)}/routine',
                body: StrengthRoutinePick(
                  routineId: option.id,
                  timeZone: await ref
                      .read(timeZoneProvider)
                      .at(ref.read(clockProvider)()),
                ).toJson(),
              );
          ref.invalidate(trainProvider);
        },
        onSomethingElse: () =>
            GoRouter.maybeOf(context)?.push(RoutineRoutes.create),
        onNotAWorkout: back,
      ),
      AsyncData() => _Message(
        onBack: back,
        banner: PulseBanner.info(
          title: 'No strength session to log',
          message: 'Pulse asks which routine it was once your watch or phone records a strength session.',
          icon: PulseIcon.train,
        ),
      ),
      AsyncError(:final error) => _Message(
        onBack: back,
        banner: PulseBanner.error(
          title: "Couldn't load the session",
          message: problemMessage(error),
        ),
        onRetry: () => ref.invalidate(logRoutineProvider(sessionId)),
      ),
      _ => _Message(onBack: back),
    };
  }
}

class _Message extends StatelessWidget {
  const _Message({required this.onBack, this.banner, this.onRetry});

  final VoidCallback onBack;
  final Widget? banner;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) => PulsePage(
    back: 'Train',
    onBack: onBack,
    title: 'Log a routine',
    children: [
      ?banner,
      if (onRetry case final onRetry?)
        PulseButton(
          label: 'Try again',
          kind: PulseButtonKind.secondary,
          onPressed: onRetry,
        ),
      if (banner == null)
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
  );
}

/// Log a routine (the log-routine card): the detected strength session, the routines it could have been (likeliest
/// first), the picked routine's template and its muscles' readiness after it, and the button that logs it.
class LogRoutineScreen extends StatefulWidget {
  const LogRoutineScreen({
    super.key,
    required this.view,
    this.pick,
    this.logged = false,
    this.onBack,
    this.onLog,
    this.onSomethingElse,
    this.onNotAWorkout,
  });

  final LogRoutineView view;

  /// The routine picked at first, by index; the linked routine, else the first.
  final int? pick;

  /// Whether the picked routine is already logged.
  final bool logged;
  final VoidCallback? onBack;
  final Future<void> Function(RoutineOption option)? onLog;
  final VoidCallback? onSomethingElse;
  final VoidCallback? onNotAWorkout;

  @override
  State<LogRoutineScreen> createState() => _LogRoutineScreenState();
}

class _LogRoutineScreenState extends State<LogRoutineScreen> {
  late int _pick =
      widget.pick ??
      switch (widget.view.options.indexWhere(
        (o) => o.id == widget.view.picked,
      )) {
        -1 => 0,
        final i => i,
      };
  late bool _logged = widget.logged;
  bool _busy = false;
  Object? _error;

  RoutineOption? get _option =>
      widget.view.options.isEmpty ? null : widget.view.options[_pick];

  Future<void> _log() async {
    final option = _option;
    if (option == null || _busy || _logged) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.onLog?.call(option);
      if (mounted) setState(() => _logged = true);
    } on Object catch (e) {
      if (mounted) setState(() => _error = e);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final view = widget.view;
    final option = _option;
    final error = _error;
    final footer = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _LogButton(
          label: option == null
              ? 'Log'
              : _logged
              ? '${option.name} logged · readiness updated'
              : 'Log ${option.name}',
          logged: _logged,
          busy: _busy,
          onPressed: option == null ? null : _log,
        ),
        const SizedBox(height: PulseSpacing.space3),
        Row(
          children: [
            Expanded(
              child: PulseButton(
                label: 'Something else',
                kind: PulseButtonKind.ghost,
                onPressed: widget.onSomethingElse,
              ),
            ),
            const SizedBox(width: PulseSpacing.space2),
            Expanded(
              child: PulseButton(
                label: 'Not a workout',
                kind: PulseButtonKind.ghost,
                onPressed: widget.onNotAWorkout,
              ),
            ),
          ],
        ),
      ],
    );
    return PulsePage(
      back: 'Train',
      onBack: widget.onBack ?? () => goBack(context, TrainRoutes.train),
      title: 'Log a routine',
      footer: footer,
      children: [
        _Detected(view: view),
        if (error != null)
          PulseBanner.error(
            title: "Couldn't log it",
            message: error is NotSignedInException
                ? 'Your session ended. Sign in again.'
                : problemMessage(error),
          ),
        PulseSection(
          title: 'Which routine was it?',
          child: Semantics(
            container: true,
            label: 'Routine',
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (view.options.isEmpty)
                  PulseBanner.info(
                    title: 'No routines yet',
                    message:
                        'Add the routines you lift, and each strength session counts toward muscle readiness '
                        'with one tap.',
                    icon: PulseIcon.train,
                  ),
                for (final (i, o) in view.options.indexed) ...[
                  if (i > 0) const SizedBox(height: PulseSpacing.space2),
                  _OptionTile(
                    option: o,
                    selected: i == _pick,
                    onTap: () => setState(() {
                      _pick = i;
                      _logged = false;
                      _error = null;
                    }),
                  ),
                ],
              ],
            ),
          ),
        ),
        if (option != null && option.exercises.isNotEmpty)
          _Template(option: option, minutes: view.minutes),
        if (option != null && option.after.isNotEmpty) _After(option: option),
      ],
    );
  }
}

class _Detected extends StatelessWidget {
  const _Detected({required this.view});

  final LogRoutineView view;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 40,
            height: 40,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: colors.strainSoft,
              borderRadius: BorderRadius.circular(12),
            ),
            child: PulseIconView(
              PulseIcon.heart,
              size: 20,
              color: colors.strain,
            ),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                PulseOverline('Detected from ${view.source}'),
                const SizedBox(height: PulseSpacing.space1),
                Text(view.title, style: sansStyle(colors.ink, weight: 600)),
                Text(view.detail, style: sansStyle(colors.inkMuted, size: 13)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _OptionTile extends StatelessWidget {
  const _OptionTile({
    required this.option,
    required this.selected,
    required this.onTap,
  });

  final RoutineOption option;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final motion = context.pulseMotion;
    final light = Theme.of(context).brightness == Brightness.light;
    final ring = selected ? colors.muscle : colors.inkFaint;
    final tag = option.tag;
    final (tagInk, tagFill) = switch (option.tagKind) {
      RoutineTagKind.warning => (colors.stateLow, colors.muscleSoft),
      RoutineTagKind.likely ||
      RoutineTagKind.alsoLikely => (colors.stateHigh, colors.recoverySoft),
      RoutineTagKind.neutral => (colors.inkMuted, colors.surface2),
    };
    final radius = BorderRadius.circular(18);
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      button: true,
      label: [option.name, option.sub, ?tag].join('. '),
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: AnimatedContainer(
          duration: motion.duration(PulseDurations.quick),
          curve: motion.curve(PulseCurves.spring),
          decoration: BoxDecoration(
            color: colors.surface1,
            borderRadius: radius,
            border: Border.all(
              color: selected
                  ? colors.muscle
                  : colors.muscle.withValues(alpha: 0),
              width: 2,
            ),
          ),
          // In the light theme an unpicked tile has the cards' hairline, inside its clear 2-point border.
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            foregroundDecoration: light && !selected
                ? BoxDecoration(
                    borderRadius: BorderRadius.circular(16),
                    border: Border.all(color: colors.line),
                  )
                : null,
            child: Row(
              children: [
                // A 22-point ring inside its 2-point border, as the card's content-box span is.
                Container(
                  width: 26,
                  height: 26,
                  alignment: Alignment.center,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    border: Border.all(color: ring, width: 2),
                  ),
                  child: selected
                      ? Container(
                          width: 10,
                          height: 10,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: colors.muscle,
                          ),
                        )
                      : null,
                ),
                const SizedBox(width: PulseSpacing.space3),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        option.name,
                        style: sansStyle(colors.ink, weight: 600),
                      ),
                      Text(
                        option.sub,
                        style: sansStyle(colors.inkMuted, size: 13),
                      ),
                    ],
                  ),
                ),
                if (tag != null) ...[
                  const SizedBox(width: PulseSpacing.space3),
                  PulseBadge(tag, ink: tagInk, fill: tagFill),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _Template extends StatelessWidget {
  const _Template({required this.option, required this.minutes});

  final RoutineOption option;
  final int minutes;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final scale = setsScale(minutes, option.usualMinutes);
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              const Expanded(child: PulseOverline('From the template')),
              Text(
                'RIR assumed 2',
                style: sansStyle(colors.inkFaint, size: 12),
              ),
            ],
          ),
          for (final (name, sets) in option.exercises) ...[
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: Text(name, style: sansStyle(colors.ink, size: 14)),
                ),
                Text(sets, style: numStyle(colors.inkMuted, size: 14)),
              ],
            ),
          ],
          if (scale != null) ...[
            const SizedBox(height: 10),
            const PulseDivider(),
            const SizedBox(height: 10),
            Text(
              '$minutes min against your usual ${option.usualMinutes} min, so sets count at $scale%.',
              style: sansStyle(colors.inkFaint, size: 13),
            ),
          ],
        ],
      ),
    );
  }
}

class _After extends StatelessWidget {
  const _After({required this.option});

  final RoutineOption option;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const Expanded(
                child: PulseOverline('Readiness after this session'),
              ),
              PulseBadge(
                'Estimated',
                ink: colors.stateMid,
                fill: colors.fuelSoft,
              ),
            ],
          ),
          for (final m in option.after) ...[
            const SizedBox(height: 10),
            _AfterRow(reading: m),
          ],
          const SizedBox(height: 10),
          Text(
            'Shaded range: set counts come from the template, not what you lifted.',
            style: sansStyle(colors.inkFaint, size: 13),
          ),
        ],
      ),
    );
  }
}

class _AfterRow extends StatelessWidget {
  const _AfterRow({required this.reading});

  final AfterReading reading;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final motion = context.pulseMotion;
    final color = bandColor(colors, bandOf(reading.readiness.toDouble()));
    final low = reading.low;
    final high = reading.high;
    final duration = motion.duration(PulseDurations.base);
    final curve = motion.curve(PulseCurves.standard);
    return Semantics(
      label:
          '${reading.name}, about ${reading.readiness}%'
          '${low != null && high != null ? ', between $low and $high' : ''}',
      excludeSemantics: true,
      child: Row(
        children: [
          SizedBox(
            width: 96,
            child: Text(
              reading.name,
              style: sansStyle(colors.ink, size: 13, weight: 600),
            ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: SizedBox(
              height: 16,
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final w = constraints.maxWidth;
                  return Stack(
                    clipBehavior: Clip.none,
                    children: [
                      Positioned(
                        left: 0,
                        right: 0,
                        top: 3,
                        height: 10,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: colors.surface2,
                            borderRadius: BorderRadius.circular(
                              PulseRadius.pill,
                            ),
                          ),
                        ),
                      ),
                      if (low != null && high != null)
                        AnimatedPositioned(
                          duration: duration,
                          curve: curve,
                          left: w * low / 100,
                          width: w * (high - low) / 100,
                          top: 3,
                          height: 10,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              color: color.withValues(alpha: 0.35),
                              borderRadius: BorderRadius.circular(
                                PulseRadius.pill,
                              ),
                            ),
                          ),
                        ),
                      AnimatedPositioned(
                        duration: duration,
                        curve: curve,
                        left: w * reading.readiness / 100 - 2,
                        width: 4,
                        top: 0,
                        height: 16,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: color,
                            borderRadius: BorderRadius.circular(2),
                          ),
                        ),
                      ),
                    ],
                  );
                },
              ),
            ),
          ),
          const SizedBox(width: 10),
          SizedBox(
            width: 48,
            child: Text(
              '${reading.readiness}%',
              textAlign: TextAlign.right,
              style: numStyle(color, size: 13),
            ),
          ),
        ],
      ),
    );
  }
}

/// The main action: a pill in `muscle`, `state-high` once logged, with a 16-point semibold label. The card's artboard
/// is 7 points shorter than its content, which squeezes this 52-point button to 45; the screen matches the card.
class _LogButton extends StatelessWidget {
  const _LogButton({
    required this.label,
    required this.logged,
    required this.busy,
    required this.onPressed,
  });

  final String label;
  final bool logged;
  final bool busy;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final motion = context.pulseMotion;
    final ink = colors.onAccent;
    return Semantics(
      button: true,
      enabled: onPressed != null && !busy,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: busy ? null : onPressed,
        child: AnimatedContainer(
          duration: motion.duration(PulseDurations.quick),
          height: 45,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: logged ? colors.stateHigh : colors.muscle,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: busy
              ? SizedBox.square(
                  dimension: PulseSpacing.space5,
                  child: CircularProgressIndicator(strokeWidth: 2, color: ink),
                )
              : Text(
                  label,
                  textAlign: TextAlign.center,
                  style: sansStyle(ink, size: 16, height: 20, weight: 600),
                ),
        ),
      ),
    );
  }
}
