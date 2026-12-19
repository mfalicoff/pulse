# Scoring engine

Pulse's scores are built on tri-planner's model (its `docs/training-science.md` is the source and evidence list; keep the two in step). The relationships between training, nutrition, sleep and the metrics are mapped in the model doc: <https://claude.ai/artifact/1ffffwd1x8qGtnz2G8EUrU>. Every constant below is a setting with a default, so it can be tuned without a release.

## Training load (from tri-planner)

- **TSS per activity**, from the best data it has, in this order: power against FTP, grade-adjusted pace against threshold pace, swim pace against CSS, heart rate against threshold HR, then duration × perceived effort. 100 = one hour at threshold. Reference: `load.activity_stress`.
- **Strength:** from template or real hard sets and the session's length, as tri-planner scores a strength activity (its TSS is duration × perceived effort: moderate, or the intensity of the matching activity in the user's settings, `load.activity_effort`).
- **Fitness (CTL)** = 42-day exponentially weighted mean of daily TSS; **fatigue (ATL)** = 7-day; **form (TSB)** = CTL − ATL. Each day moves fitness 1/42 and fatigue 1/7 of the way towards that day's TSS. From the same series: the **acute:chronic ratio** = ATL ÷ CTL (none while CTL is 0), and the **weekly ramp** = CTL on the day minus CTL 7 days before (none with under 8 days), the planner's `ramp` signal. Reference: `load.load_series`; in Rust, `apps/backend/src/load.rs`, which matches `contracts/fixtures/load`.
- TRIMP (Banister, heart-rate reserve) is kept only as a fallback for an activity with heart rate and nothing else when no threshold HR is set.

## Strain (0–21, live)

Strain = 21 × (1 − e^(−TSS_day / k)), with k = 90 by default: 50 TSS ≈ 9, 100 ≈ 14, 150 ≈ 17, 200 ≈ 19. It moves during the day as activities and steps arrive (steps add a small TSS-equivalent: 10,000 steps ≈ 10).

Today's strain target comes from recovery: green 14–18, yellow 10–14, red 0–10, then narrowed by the plan's session for the day when there is one (v2).

## Recovery (0–100, each morning)

tri-planner's readiness compares last night's HRV, sleep, resting HR and this morning's body battery with the user's own baselines (`readiness.normal_range`, `seven_day_baseline`, `usual_sleep`) and gives green, yellow or red. Pulse keeps that verdict and adds a number:

- z-scores against the same baselines: ln(rMSSD) HRV weight 0.5, resting HR (inverted) 0.2, sleep vs need 0.2, overnight stress (inverted) 0.1; missing inputs drop out and weights re-normalise.
- Score = 100 × Φ(weighted z / 1.2), where Φ is the normal CDF, then bounded by the readiness verdict so the two never disagree: green → 67–100, yellow → 34–66, red → 0–33.
- Caps: illness check-in → at most 33; energy deficit over 25% → at most 66. First 14 days: "calibrating".

## Sleep (0–100)

50% duration against tonight's need (baseline need + strain debt + sleep debt − naps), 20% consistency (bed and wake drift), 15% efficiency, 15% deep + REM against the user's own 30-day share.

## Fuel (0–100, provisional during the day)

35% energy against target, 35% protein against target, 20% carbs against the day's training need, 10% timing (protein spread over the day, no large meal within 2 h of bed). Targets come from tri-planner's `nutrition.py` (carbs and protein by planned training, energy availability, the weight trend).

## Muscle readiness (per muscle and overall)

As in the model doc: fatigue per muscle F = Σ w_m × E(RIR) × K(%1RM) × X_ex per hard set, decaying with a half-life of 18–30 h by muscle size, modulated by recovery, sleep, energy balance and protein. Readiness = 100 × e^(−F/C).

- Muscles: chest, front, side and rear delts, biceps, triceps, forearms, lats, upper back, lower back, abs, glutes, quads, hamstrings, adductors, calves. Each exercise maps to them with w_m = 1.0 primary, 0.5 secondary, 0.25 stabiliser, and X = 1.2 for long-length eccentric lifts, 0.8 for machines and cables, 1.0 otherwise. The built-in map is `apps/backend/src/exercises/catalogue.rs`; an exercise it doesn't know is mapped once by the user.
- Template sets: E at RIR 2, K = 1, marked "estimated", shown as a range.
- Cardio adds load at a lower weight: running loads calves and quads (more with descent), cycling quads and glutes.
- Overall = mean of the 6 muscles trained most in the last 14 days.
- Feeds the planner: tri-planner's "tired legs" rule reads leg readiness instead of leg sets alone.

## Fitness trend

Fitness, fatigue and form with VO2max and aerobic efficiency; the state is Building, Maintaining, Detraining or Overreaching (model doc, "Score definitions").

## Zones

Per sport and per user, versioned by date so past workouts keep the zones they were recorded with.

| Type | Methods | Default |
| --- | --- | --- |
| Heart rate (running, cycling, other) | % LTHR (Friel), % HR reserve (Karvonen), % max HR, Garmin's, custom | % LTHR: Z1 < 85, Z2 85–89, Z3 90–94, Z4 95–99, Z5 ≥ 100 |
| Run pace | % of threshold pace | Z1 > 129%, Z2 114–129, Z3 106–113, Z4 99–105, Z5 < 99 |
| Power | Coggan, % FTP | 55, 75, 90, 105, 120, 150 |
| Swim pace | Offsets from CSS | |

Thresholds come from Garmin detections, tests (`threshold_tests.py`), races or manual entry; a new value implied by a workout (a 5-minute power best, a faster LTHR) is suggested, never applied without the user.

## Workout metrics

Shown when the recording has the data (the model doc's "Workout views and metrics by type" lists each section): NP, IF, TSS, variability index, efficiency factor, power and pace curves, aerobic and power:HR decoupling, time in zone, splits, running dynamics, recovery HR at 60 and 120 s (compared within the same sport), training effect, muscle load, energy and carbs used.

## Menstrual cycle (opt-in)

Off by default; turned on in Settings by the user. Sources: Health Connect / HealthKit cycle data, or periods logged in Pulse, plus symptoms in the check-in.

- **Phase** estimated from period start dates (follicular, ovulation window, luteal, menstruation), with the cycle length learned from the user's own history.
- **Baselines by phase:** resting HR usually rises and HRV falls in the luteal phase. Once 3 cycles are recorded, recovery compares each morning with the baseline for the same phase, so an expected luteal change isn't scored as poor recovery. Before that, the morning shows "luteal phase: resting HR often runs higher" as context.
- **No prescriptive training changes by default:** evidence for phase-based training is weak and mixed. Pulse shows phase and symptoms next to recovery and lets the user note how training felt; learned correlations (v3) may then show personal patterns.
- **Privacy:** stored encrypted per user, never in logs, never in a notification's text, excluded from any admin view, deletable on its own.
  - **Encryption:** the same scheme as per-user secrets (architecture.md, Multi-user): XChaCha20-Poly1305 with the server key, the user id and the kind `cycle` bound as associated data, stored as `v1:<key id>:…`. This covers the check-in's cycle answers and the menstruation samples from Health Connect / HealthKit.
  - **No server key:** if the server has no key file, cycle tracking can't be turned on and cycle data is refused, so it's never stored in plain text.
  - **Opt-in:** cycle data is accepted only while the user's cycle tracking setting is on. "Delete all cycle data" removes the check-ins' cycle answers and the menstruation samples.
