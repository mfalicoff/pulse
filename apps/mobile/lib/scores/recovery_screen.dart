import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart';
import '../theme/pulse_theme.dart';
import '../widgets/draft_icons.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_page.dart';
import '../widgets/pulse_tab_bar.dart';
import 'score_data.dart';
import 'score_widgets.dart';

/// The colour of a recovery level: `recovery` green, `state-mid` yellow, `state-low` red.
Color levelColor(PulseColors colors, RecoveryLevel? level) => switch (level) {
  RecoveryLevel.green => colors.recovery,
  RecoveryLevel.yellow => colors.stateMid,
  RecoveryLevel.red => colors.stateLow,
  null => colors.inkMuted,
};

/// The Recovery detail for [date] (today when null), loaded from the server, over the day or the range picked.
class RecoveryRoute extends ConsumerStatefulWidget {
  const RecoveryRoute({super.key, this.date});

  final String? date;

  @override
  ConsumerState<RecoveryRoute> createState() => _RecoveryRouteState();
}

class _RecoveryRouteState extends ConsumerState<RecoveryRoute> {
  /// The range picked: 0 for the day, then Week, Month and 6M ([scoreRanges]).
  var _range = 0;

  @override
  Widget build(BuildContext context) {
    final date = widget.date;
    final range = scoreRanges[_range];
    final provider = range == null
        ? recoveryProvider(date)
        : recoveryRangeProvider((date: date, range: range));
    final value = ref.watch(provider);
    return RecoveryScreen(
      view: value.value,
      error: value.hasError && !value.isLoading ? value.error : null,
      range: _range,
      onRange: (i) => setState(() => _range = i),
      onRetry: () => ref.invalidate(provider),
      onRefresh: () async {
        ref.invalidate(provider);
        await ref.read(provider.future).then((_) {}, onError: (_) {});
      },
    );
  }
}

/// Recovery (the recovery card): the score and its verdict, what made it, HRV and resting heart rate over 14 days,
/// the last 7 days, and what moved it. Built from [view]; with none it shows [error] or a spinner.
class RecoveryScreen extends StatelessWidget {
  const RecoveryScreen({
    super.key,
    required this.view,
    this.error,
    this.range = 0,
    this.onRange,
    this.onRetry,
    this.onRefresh,
  });

  final RecoveryView? view;

  /// The range shown, and how to pick another ([ScorePage]).
  final int range;
  final ValueChanged<int>? onRange;
  final Object? error;
  final VoidCallback? onRetry;
  final Future<void> Function()? onRefresh;

  @override
  Widget build(BuildContext context) {
    final view = this.view;
    return ScorePage(
      title: 'Recovery',
      tab: PulseTab.today,
      firstRange: 'Day',
      range: range,
      onRange: onRange,
      // The card has the button; the sheet it opens has no card yet.
      info: () {},
      onBack: () => goBack(context, '/'),
      loading: view == null,
      error: error,
      errorTitle: "Couldn't load your recovery",
      onRetry: onRetry,
      onRefresh: onRefresh,
      children: view == null ? const [] : _content(context, view),
    );
  }

  List<Widget> _content(BuildContext context, RecoveryView view) {
    final colors = context.pulseColors;
    final hrv = view.hrv;
    final restingHr = view.restingHr;
    return [
      _Hero(view: view),
      if (view.components.isNotEmpty) _Components(view: view),
      if (hrv != null)
        _SeriesCard(
          title: view.hrvTitle,
          series: hrv,
          height: 120,
          color: colors.recovery,
          band: colors.recoverySoft,
        ),
      if (restingHr != null)
        _SeriesCard(
          title: view.restingHrTitle,
          series: restingHr,
          height: 100,
          color: colors.strain,
          band: colors.strainSoft,
        ),
      if (view.week.isNotEmpty)
        ScoreCard(
          children: [
            CardHeader(view.weekTitle),
            WeekBars(
              days: view.week,
              max: 100,
              color: colors.recovery,
              semanticLabel: [
                for (final d in view.week)
                  '${d.label} ${d.value?.round() ?? 'no score'}',
              ].join(', '),
            ),
            if (view.weekCaption case final caption?) ChartCaption(caption),
          ],
        ),
      if (view.moved.isNotEmpty) ...[
        const SectionTitle('Things that moved it'),
        IconRowList(
          rows: [
            for (final m in view.moved)
              (
                IconRowView(
                  title: m.title,
                  note: m.note,
                  value: m.value,
                  unit: m.unit,
                ),
                _movedIcon(colors, m.kind),
                switch (m.tone) {
                  MovedTone.neutral => null,
                  MovedTone.helped => colors.recovery,
                  MovedTone.hurt => colors.stateMid,
                },
              ),
          ],
        ),
      ],
    ];
  }

  static Widget _movedIcon(PulseColors colors, MovedKind kind) =>
      switch (kind) {
        MovedKind.alcohol => IconTile(
          fill: colors.recoverySoft,
          icon: DraftIconView(
            DraftIcon.glass,
            size: 20,
            color: colors.recovery,
          ),
        ),
        MovedKind.meal => IconTile(
          fill: colors.fuelSoft,
          icon: DraftIconView(DraftIcon.clock, size: 20, color: colors.fuel),
        ),
        MovedKind.training => IconTile(
          fill: colors.strainSoft,
          icon: PulseIconView(PulseIcon.flame, size: 20, color: colors.strain),
        ),
      };
}

class _Hero extends StatelessWidget {
  const _Hero({required this.view});

  final RecoveryView view;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final color = levelColor(colors, view.level);
    final score = view.score;
    final reason = view.reason;
    final target = view.target;
    return ScoreCard(
      hero: true,
      children: [
        Row(
          children: [
            ScoreRing(
              value: score?.toString() ?? '—',
              fraction: (score ?? 0) / 100,
              caption: 'of 100',
              color: color,
            ),
            const SizedBox(width: PulseSpacing.space5),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  // The card's badge stretches across the column.
                  SizedBox(
                    width: double.infinity,
                    child: TagBadge(
                      view.badge,
                      ink: color,
                      fill: view.level == RecoveryLevel.green
                          ? colors.recoverySoft
                          : colors.surface2,
                      dot: true,
                    ),
                  ),
                  if (reason != null) ...[
                    const SizedBox(height: PulseSpacing.space2),
                    Text(reason, style: sansStyle(colors.ink)),
                  ],
                  if (target != null) ...[
                    const SizedBox(height: PulseSpacing.space2),
                    Text(
                      target,
                      style: sansStyle(colors.inkMuted, size: 13, height: 18),
                    ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _Components extends StatelessWidget {
  const _Components({required this.view});

  final RecoveryView view;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final note = view.baselineNote;
    return ScoreCard(
      children: [
        CardHeader(
          view.componentsTitle,
          trailing: note == null ? null : HeaderNote(note),
        ),
        for (final c in view.components) _ComponentRow(component: c),
        Padding(
          padding: const EdgeInsets.only(left: 108, right: 64),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text('lowers', style: sansStyle(colors.inkFaint, size: 11)),
              Text('raises', style: sansStyle(colors.inkFaint, size: 11)),
            ],
          ),
        ),
      ],
    );
  }
}

class _ComponentRow extends StatelessWidget {
  const _ComponentRow({required this.component});

  final ComponentView component;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final z = component.z;
    final color = z == null
        ? colors.inkMuted
        : z >= 0
        ? colors.recovery
        : colors.stateMid;
    // ±2 SD fills half the track.
    final share = z == null ? 0.0 : (z.abs() / 4).clamp(0.0, 0.5);
    return Semantics(
      label: '${component.name}, ${component.note}, ${component.value}',
      excludeSemantics: true,
      child: Row(
        children: [
          SizedBox(
            width: 96,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  component.name,
                  style: sansStyle(
                    colors.ink,
                    size: 14,
                    height: 20,
                    weight: 600,
                  ),
                ),
                Text(
                  component.note,
                  style: sansStyle(colors.inkMuted, size: 12, height: 16),
                ),
              ],
            ),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final w = constraints.maxWidth;
                return TrackBar(
                  children: [
                    Positioned(
                      left: w / 2,
                      top: -3,
                      bottom: -3,
                      width: 1,
                      child: ColoredBox(color: colors.inkFaint),
                    ),
                    if (share > 0)
                      Positioned(
                        left: z! >= 0 ? w / 2 : w / 2 - share * w,
                        width: share * w,
                        top: 0,
                        bottom: 0,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: color,
                            borderRadius: BorderRadius.circular(
                              PulseRadius.pill,
                            ),
                          ),
                        ),
                      ),
                  ],
                );
              },
            ),
          ),
          const SizedBox(width: PulseSpacing.space3),
          SizedBox(
            width: 64,
            child: Text(
              component.value,
              textAlign: TextAlign.right,
              style: numStyle(color, size: 14, semibold: true),
            ),
          ),
        ],
      ),
    );
  }
}

class _SeriesCard extends StatelessWidget {
  const _SeriesCard({
    required this.title,
    required this.series,
    required this.height,
    required this.color,
    required this.band,
  });

  final String title;
  final SeriesView series;
  final double height;
  final Color color;
  final Color band;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final change = series.change;
    final value = series.value;
    final caption = series.caption;
    return ScoreCard(
      children: [
        CardHeader(
          title,
          trailing: change == null
              ? null
              : TagBadge(
                  change,
                  ink: series.better ? colors.recovery : colors.stateMid,
                  fill: series.better ? colors.recoverySoft : colors.surface2,
                ),
        ),
        if (value != null)
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text(
                value,
                style: numStyle(
                  colors.ink,
                  size: 32,
                  height: 36,
                  semibold: true,
                ),
              ),
              if (caption != null) ...[
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    caption,
                    style: sansStyle(colors.inkMuted, size: 13),
                  ),
                ),
              ],
            ],
          ),
        ScoreLineChart(
          chart: series.chart,
          height: height,
          color: color,
          band: band,
          semanticLabel: title,
        ),
      ],
    );
  }
}
