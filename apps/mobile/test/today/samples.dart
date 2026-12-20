// The today card's invented morning, as the server would send it and as Today shows it. No real person's data.
import 'package:pulse/api/api.g.dart';
import 'package:pulse/theme/tokens.g.dart';
import 'package:pulse/today/today_data.dart';

/// Friday 18 December 2026, 6:58 am, local time.
final sampleSyncedAt = DateTime(2026, 12, 18, 6, 58);

/// A green recovery morning with every source connected.
Day sampleDay() => Day(
  date: '2026-12-18',
  syncedAt: sampleSyncedAt.toUtc(),
  recovery: const RecoverySummary(
    status: RecoveryStatus.scored,
    score: 82,
    level: RecoveryLevel.green,
    title: 'Ready to push',
    hrvMs: 58.2,
    hrvChangePct: 6.3,
    restingHr: 50,
    restingHrChange: -2.1,
    asleepS: 7 * 3600 + 56 * 60,
    missing: [],
  ),
  strain: const StrainSummary(
    strain: 6.83,
    target: StrainTarget(low: 14, high: 18),
    missing: [],
  ),
  sleep: const SleepSummary(
    status: SleepStatus.scored,
    score: 88,
    asleepS: 7 * 3600 + 56 * 60,
    needS: 8 * 3600 + 10 * 60,
  ),
  fuel: const FuelSummary(
    score: 71,
    provisional: true,
    energyKcal: 1840,
    energyTargetKcal: 2450,
    proteinG: 120,
    carbohydrateG: 188,
    missing: [],
  ),
  muscles: const MuscleSummary(
    overall: MuscleOverall(
      readiness: 64.2,
      band: MuscleBand.trainable,
      estimated: false,
    ),
    rest: [Muscle.quads, Muscle.glutes],
  ),
  timeline: [
    TimelineItem(
      kind: TimelineItemKind.sleep,
      startAt: DateTime(2026, 12, 17, 23, 2).toUtc(),
      endAt: DateTime(2026, 12, 18, 6, 58).toUtc(),
      sources: const ['garmin'],
      score: 88,
    ),
    TimelineItem(
      kind: TimelineItemKind.meals,
      startAt: DateTime(2026, 12, 18, 7, 40).toUtc(),
      sources: const ['macrofactor'],
      meals: 2,
      energyKcal: 1840,
    ),
    TimelineItem(
      kind: TimelineItemKind.activity,
      startAt: DateTime(2026, 12, 18, 12, 40).toUtc(),
      endAt: DateTime(2026, 12, 18, 13, 14).toUtc(),
      sources: const ['garmin'],
      activity: DayActivity(
        id: 'garmin:1001',
        sport: 'other',
        typeKey: 'walking',
        name: 'Easy walk',
        startAt: DateTime(2026, 12, 18, 12, 40).toUtc(),
        durationS: 34 * 60,
        sources: const ['garmin'],
        tss: 18,
        tssMethod: TssMethod.heartRate,
        strain: 3.1,
      ),
    ),
  ],
);

/// The card's insights, as the design card words them (the server's v1 rules word them from the day's data).
const sampleInsights = [
  InsightView(
    domain: TodayDomain.recovery,
    icon: PulseIcon.flame,
    title: 'Good day for intervals',
    body: 'Recovery is 82 and form is +4. Aim for strain 14–18: try 5 × 4 min in Zone 4.',
    action: 'See why',
  ),
  InsightView(
    domain: TodayDomain.muscle,
    icon: PulseIcon.body,
    title: "Run, don't squat",
    body: "Quads at 35% after Wednesday's legs. Cycling or upper body today; legs are ready Sunday.",
    action: 'Open muscle map',
    route: '/train',
  ),
  InsightView(
    domain: TodayDomain.fuel,
    icon: PulseIcon.fuel,
    title: 'Add carbs before tonight',
    body: '188 g of today’s 290 g. About 100 g by 4:30 pm keeps the last intervals sharp.',
  ),
];

/// Today as the card shows it: the sample day on a 12-hour clock, with the card's insights, its meals named, and the
/// plan's session (v2) at the end of the timeline.
TodayView sampleToday() {
  final day = todayView(sampleDay(), clock12h: true);
  return TodayView(
    date: day.date,
    syncLabel: day.syncLabel,
    recovery: day.recovery,
    strain: day.strain,
    sleep: day.sleep,
    fuel: day.fuel,
    muscles: day.muscles,
    insights: sampleInsights,
    timeline: [
      for (final entry in day.timeline)
        entry.kind == TimelineKind.meals
            ? TimelineEntry(
                kind: entry.kind,
                title: 'Breakfast, lunch',
                subtitle: entry.subtitle,
                value: entry.value,
                unit: entry.unit,
              )
            : entry,
      const TimelineEntry(
        kind: TimelineKind.planned,
        title: 'Planned: intervals',
        subtitle: '6:00 pm · 5 × 4 min Zone 4',
        value: '~9',
        unit: 'est. strain',
      ),
    ],
  );
}
