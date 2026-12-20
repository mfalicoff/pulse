# Scoring engine

Pulse's scores are built on tri-planner's model (its `docs/training-science.md` is the source and evidence list; keep the two in step). The relationships between training, nutrition, sleep and the metrics are mapped in the model doc: <https://claude.ai/artifact/1ffffwd1x8qGtnz2G8EUrU>. Every constant below is a setting with a default, so it can be tuned without a release.

## Training load (from tri-planner)

- **TSS per activity**, from the best data it has, in this order: power against FTP, grade-adjusted pace against threshold pace, swim pace against CSS, heart rate against threshold HR, then duration × perceived effort. 100 = one hour at threshold. Reference: `load.activity_stress`.
- **Strength:** from template or real hard sets and the session's length, as tri-planner scores a strength activity (its TSS is duration × perceived effort: moderate, or the intensity of the matching activity in the user's settings, `load.activity_effort`).
- **Fitness (CTL)** = 42-day exponentially weighted mean of daily TSS; **fatigue (ATL)** = 7-day; **form (TSB)** = CTL − ATL. Each day moves fitness 1/42 and fatigue 1/7 of the way towards that day's TSS. From the same series: the **acute:chronic ratio** = ATL ÷ CTL (none while CTL is 0), and the **weekly ramp** = CTL on the day minus CTL 7 days before (none with under 8 days), the planner's `ramp` signal. Reference: `load.load_series`; in Rust, `apps/backend/src/load.rs`, which matches `contracts/fixtures/load`.
- TRIMP (Banister, heart-rate reserve) is kept only as a fallback for an activity with heart rate and nothing else when no threshold HR is set. The workout detail shows each workout's TRIMP next to its TSS (What a workout did, below).

## Strain (0–21, live)

Strain = 21 × (1 − e^(−TSS_day / k)), with k = 90 by default: 50 TSS ≈ 9, 100 ≈ 14, 150 ≈ 17, 200 ≈ 19. It moves during the day as activities and steps arrive (steps add a small TSS-equivalent: 10,000 steps ≈ 10). Only the steps taken outside the day's activities count, so a run's steps aren't counted twice; a stretch of steps that overlaps an activity keeps the share outside it. On a day the phone sent no steps, Garmin's daily count is one stretch over the day (so far), so its share during the activities comes off the same way. With no step data the strain is the activities' alone, and it says steps are missing. The Strain screen's steps row shows the steps' share of the day's strain: the day's strain less the strain the activities' TSS alone would give. The curve flattens as TSS grows, so the same steps add less on a hard day than on a rest day, and the activities' rows (each scored alone) and the steps' share don't add up to the day's strain.

Today's strain target comes from recovery: green 14–18, yellow 10–14, red 0–10, by the band the recovery score falls in (so a score capped by illness or an energy deficit gets the lower target), then narrowed by the plan's session for the day when there is one (v2). While recovery has no score (calibrating) there is no target.

Garmin's all-day stress doesn't count toward strain: strain is training load (TSS) and steps only, and the Strain screen has no day-stress row.

Every constant (the 21, k, steps per TSS, each target) is a setting with a default.

## Recovery (0–100, each morning)

tri-planner's readiness compares last night's HRV, sleep, resting HR and this morning's body battery with the user's own baselines (`readiness.normal_range`, `seven_day_baseline`, `usual_sleep`) and gives green, yellow or red. In Rust, `apps/backend/src/readiness.rs`, which matches `contracts/fixtures/readiness`. Pulse keeps that verdict and adds a number (`apps/backend/src/recovery.rs`):

- z-scores against the same baselines (the 28 nights before the day, at least 14 of them, as readiness): ln(rMSSD) HRV weight 0.5, resting HR (inverted) 0.2, sleep vs need 0.2, overnight stress (inverted) 0.1; missing inputs drop out and weights re-normalise. Each z is the value's distance from the window's mean in the window's sample standard deviations, held within ±3 so one extreme night can't outweigh the rest. Sleep is measured from tonight's need (the sleep score's) or, until there is one, from the usual night (the median); stress is Garmin's daily average. HRV is Garmin's only, one baseline from one source: Garmin sends rMSSD, taken as ln(rMSSD), while HealthKit records SDNN, which is on another scale, so phone HRV is left out rather than mixed into the baseline. Each night has one value per input: Garmin's HRV, resting heart rate and stress, and the night's sleep from the sleep history (Garmin's night, else the phone's). An input with no value for the night, or too few nights for a baseline, is listed as missing.
- Score = 100 × Φ(weighted z / 1.2), where Φ is the normal CDF, rounded to a whole number, then bounded by the readiness verdict so the two never disagree: green → 67–100, yellow → 34–66, red → 0–33. No verdict, or no weighted input (only body battery), means no score.
- Caps: illness check-in → at most 33; energy deficit over 25% (of the day's energy target) → at most 66. A cap is shown only when it lowered the score. First 14 days, counted from the user's first night of data: "calibrating", no score.

## Sleep (0–100)

50% duration against tonight's need (baseline need + strain debt + sleep debt − naps), 20% consistency (bed and wake drift), 15% efficiency, 15% deep + REM against the user's own 30-day share. In Rust, `apps/backend/src/sleep.rs`.

- **Nights and naps.** A night belongs to the local date it ends on, a nap to the date it starts on. Garmin's daily sleep summary gives the night (time asleep, the stages, awake time, the sleep window and its UTC offset) and the day's naps; its per-night sleep data gives the stage timeline, the wake count, the lowest heart rate during sleep with its time, and the average breathing rate. On a date Garmin has no sleep for, the phone's sleep sessions count: sessions under 60 min apart are one night, and a session under 3 h asleep that starts between 10:00 and 20:00 local is a nap. Of the nights ending on one date, the longest counts. A night's timeline comes from the same source as its totals (a phone's "in bed" and "out of bed" stretches left out, its unstaged sleep shown as asleep); without Garmin's count, the wakes are the stretches awake between the first and the last stretch asleep.
- **Need** for a night = baseline + strain adjustment + debt repayment − naps, never below 0:
  - **Baseline:** 8 h until it is learned: the median sleep (the night plus the naps of the day before it) of the nights after a rest day (strain under 7) among the 60 before, once there are 7 of them, held within 7–10 h (adults need 7 h or more; Watson et al. 2015).
  - **Strain:** 5 min per point of the day before's strain over 10 (strain 16 adds 30 min).
  - **Debt:** each of the 7 nights before that slept (with the day before's naps) under the baseline adds the shortfall; a quarter of the total is added, at most 90 min. The debt is counted against the baseline, not each night's full need, so one short night isn't counted twice.
  - **Naps:** the naps of the day before the night come off.
- **Duration:** time asleep against the need, in proportion, 100 at or above it.
- **Consistency:** bed and wake times as local clock times against their usual, the circular mean of the 7 nights before (at least 3 with times), so 23:50 and 00:10 are 20 min apart. The drift is the mean of the two differences: 100 at 30 min or less, 0 at 90 min, linear between (the model doc: within about 30 min is good, over 60 min is flagged).
- **Efficiency:** asleep ÷ in bed (the sleep window; with Garmin and no window, asleep + awake): 0 at 70% or under, 100 at 90% or over, linear between.
- **Restorative:** the night's deep + REM share of time asleep against the mean share of the 30 nights before (at least 7 with stages), in proportion, 100 at or above it.
- **Missing inputs:** a part without its inputs drops out and the others re-weight: no bed and wake times, time in bed or stages for the night (`no_data`), or too few nights before to compare with (`building_baseline`). Duration always counts when there is a night. No night, no score; the need is still given.
- **Each stage against its usual** (shown, not scored): deep, REM and light sleep's share of time asleep is `low`, `normal` or `high` against the mean share of the 30 nights before, give or take one standard deviation (at least 7 nights with that stage). Without them, or without the stage for the night, it is left out.
- **Calibrating:** the first 14 days from the user's first night have a need but no score.
- The score is rounded to a whole number, a tie to the even one. Recovery measures last night's sleep from this need.

## Fuel (0–100, provisional during the day)

35% energy against target, 35% protein against target, 20% carbs against the day's training need, 10% timing (protein spread over the day, no large meal within 2 h of bed). Targets come from tri-planner's `nutrition.py` (carbs and protein by planned training, energy availability, the weight trend), ported to `apps/backend/src/nutrition.rs`, which matches `contracts/fixtures/nutrition`. The score is `apps/backend/src/fuel.rs`.

- **Energy:** intake against the day's expenditure: MacroFactor's when it sent one, otherwise the resting estimate for the trend weight plus the training's calories (`nutrition.energy_days`). 100 within 10% either side, 0 at 50% either side, linear between.
- **Protein:** intake against the bottom of the day's range (1.6–2.0 g/kg): in proportion up to it, 100 at or above it.
- **Carbs:** intake against the day's range (`nutrition.day_targets`: the band by the day's planned training, loading before a race, the under-fuelling raise): in proportion up to its bottom, 100 within it, then down to 0 at twice its top.
- **Timing:** food entries within 30 minutes of each other are one meal. The protein spread is the meals with at least 0.3 g/kg of protein (at least 20 g, and 20 g without a weight), full marks at 3. With a bedtime, a meal holding 30% or more of the day's energy that starts in the 2 h before bed scores the bed half 0, otherwise 100; timing is the average of the two halves, or the spread alone without a bedtime. Entries whose time is unknown (data-sources.md, "Health Connect and HealthKit") count toward the totals but are left out of timing.
- **Missing inputs:** a part without its inputs drops out and the other weights re-normalise, and the score names what is missing: no expenditure and no weight (energy), no weight (protein and carbs), no entry with a known time (timing), no bedtime (the bed half). Daily totals alone (a MacroFactor import) score everything but timing. With no food logged there is no score.
- **Provisional:** until the day is over the score compares what has been eaten so far with the whole day's targets, so it rises through the day; it is marked provisional and becomes final once the day ends.
- The score is rounded to a whole number, a tie to the even one.

## Muscle readiness (per muscle and overall)

As in the model doc: fatigue per muscle F = Σ w_m × E(RIR) × K(%1RM) × X_ex per hard set, decaying with a half-life of 18–30 h by muscle size, modulated by recovery, sleep, energy balance and protein. Readiness = 100 × e^(−F/C). In Rust, `apps/backend/src/muscle_readiness.rs`.

- Muscles: chest, front, side and rear delts, biceps, triceps, forearms, lats, upper back, lower back, abs, glutes, quads, hamstrings, adductors, calves. Each exercise maps to them with w_m = 1.0 primary, 0.5 secondary, 0.25 stabiliser, and X = 1.2 for long-length eccentric lifts, 0.8 for machines and cables, 1.0 otherwise. The built-in map is `apps/backend/src/exercises/catalogue.rs`; an exercise it doesn't know is mapped once by the user, and until then its sets add nothing and the score names it.
- Hard sets: every logged set but the warm-ups, landing at the session's end. E: RIR 0 = 1.0, 1 = 0.9, 2 = 0.8, 3 = 0.65, 4 = 0.5, 5 and over = 0.3, a fractional RIR in between; no RIR counts as RIR 2. K: the set's weight against the best estimated 1RM of that lift so far (Epley with the reps in reserve, load × (1 + (reps + RIR)/30), the set's own included): 1.15 above 85%, 0.85 below 60% unless at RIR 1 or less, 1.0 otherwise or without a weight.
- Template sets: E at the routine exercise's RIR (0 to 10, set per exercise; RIR 2 when it has none), K = 1, marked "estimated", shown as a range: the same sets at one RIR fewer (the low end, never under 0) and one more (the high end), RIR 1 to 3 by default.
- Cardio adds load at a lower weight, as hard-set equivalents: running 0.15 per km, each 100 m of descent counting as another km, on calves and quads (primary) and hamstrings and glutes (secondary); cycling 0.15 per 10 minutes at zone 3 or above, on quads and glutes (primary) and calves (secondary). A run without a distance or a ride without time in zone adds nothing and is listed as missing.
- Size: small (biceps, triceps, side and rear delts, calves, forearms, abs) half-life 18 h, C = 6 hard sets; medium (chest, front delts, lats, upper back) 24 h, C = 8; large or eccentric-loaded (quads, glutes, hamstrings, adductors, lower back) 30 h, C = 8. Training age scales C: beginner 0.75×, advanced 1.25×.
- Recovery rate r, per day, from that day's start: 1.0 normally; × 0.85 for each of recovery under 50, sleep under 6 h, an energy deficit over 25% and protein under 1.2 g/kg (never under 0.6); 1.15 with recovery at 67 or more, no energy deficit and protein at 1.6 g/kg or more. The half-life is divided by r, so the decay over a stretch of time is 2^(−hours × r / h). An input the day lacks counts as neither slow nor fast, and today's missing ones are listed.
- Bands: 80–100 ready, 60–79 trainable (lighter), 40–59 recovering, under 40 rest.
- Overall = mean of the 6 muscles trained most in the last 14 days (by their undecayed load; ties in the list's order above), so untrained muscles don't inflate it; estimated, with a range, when one of them is. None when no muscle was trained.
- Feeds the planner: tri-planner's "tired legs" rule reads leg readiness instead of leg sets alone.

## The day endpoints

`/api/v1/days/{date}` and its Recovery, Strain, Sleep and Train details (`apps/backend/src/days.rs`) compute every score above on the server from the inputs read for the date, so the app computes none. What they add:

- **Activities** are scored from their merged summary (average power, distance, average heart rate, duration) against the zones in force on their date, as Training load above; a day's TSS is the sum of its activities', and fitness, fatigue and form start from zero 120 days before the date.
- **Recovery's inputs:** the night's need (the sleep score's), the morning check-in's illness, and the day before's energy deficit: (expenditure − intake) ÷ expenditure, from a day that is over.
- **Fuel's targets** take the day's recorded activities as its training until Pulse plans training (v2); the bedtime is the next night's. Intake is the phone's food entries, else MacroFactor's daily totals.
- **Muscle readiness** is computed at the end of a past date, or now. Each day's recovery rate takes its recovery score, the night's sleep, and the energy balance and protein of a day that is over. A run's descent and a ride's minutes at zone 3 or above come from its recording (power zones with power, else the sport's heart rate zones). A muscle's **ready time** is when its fatigue decays to readiness 80 at today's rate. **Last trained** is the last local date a set trained it as a primary or secondary muscle, or cardio loaded it; its sets that day count 1 where primary and 0.5 where secondary.
- **Weekly hard sets** run from Monday to the date, 1 per set where the muscle is primary and 0.5 where secondary; a group (chest; back: lats, upper and lower back; shoulders: the three delts; arms: biceps, triceps, forearms; quads; hamstrings; glutes) shows its most-trained muscle, so one row isn't counted twice. The growth range is 10–20 sets a week.
- **The next routine** is the likeliest, ranked as a strength session's suggestions (the routine due in the user's rotation, the order followed, weekday, longest ago), for the date, or for the day after once a linked session is done on it. Its estimated strain is its usual length at a moderate effort. **A routine's preview** is its primary muscles' readiness if its template sets (unscaled, at each exercise's RIR, with its range) were done now. For a strength session (Log a routine, `session_id`), it is that session done as the routine instead: the template scaled by the session's length against the routine's usual length (0.7–1.3, as a linked session's template), landing at the session's end, with the session's own sets left out so a linked session isn't counted twice; its muscles not ready are taken without the session too.
- **Tonight's bedtime** is the usual wake time (the circular mean of the week's nights, from 3 of them) less tonight's need divided by the last night's efficiency.
- **Week, Month and 6M** (`/api/v1/days/{date}/recovery/range`, `/strain/range` and `/sleep/range`, `apps/backend/src/days/ranges.rs`) cover the 7 or 30 days ending on the date, one point a day, or the 26 weeks ending on it (182 days), one point a week holding the mean of its days. They compute no new score: each day's score is the Day tab's, read 120 days behind the oldest day so its baselines are the same, and the range only averages, adds up and counts. Recovery: the mean of the scored mornings (rounded) with the level whose band holds it, how many mornings were green, yellow and red, each input's mean z-score, weight and value over the mornings it counted in, and HRV and resting heart rate per point with their mean and the date's normal range. Strain: the mean day's strain, the range's training stress, the mean steps outside the activities over the days with steps, the activities by sport and type (count, time, distance, stress, and the mean of each session's own strain), time in heart rate zones over every recorded activity, and training load on the date, from the same 120 days as the Day tab. Sleep: the mean score of the scored nights, the mean night (asleep, need, in bed, efficiency, stages, each over the nights that have it), the usual bed and wake times (circular means, from 3 nights) with the nights' mean drift from them, each point's usual times, and the mean overnight HRV and resting heart rate. A range has no target, no tonight and no insight sentences.

## Insights

The sentences the day screens show are worded on the server by a fixed set of v1 rules (`apps/backend/src/insights.rs`), from the scores and inputs above. They learn nothing (learned insights are v3's). Each carries `based_on`, the inputs it read (`recovery`, `training_load`, `strain`, `sleep`, `hrv`, `resting_hr`, `check_in`, `food`, `muscle_readiness`, `routine`, `weekly_sets`), and is left out when an input it needs is missing. Days are named as "today", "yesterday" or a weekday; no sentence carries a clock time, so none depends on the 12- or 24-hour setting. The sentences carry the user's values, so they are never logged.

- **Today, "For you"** (`Day.insights`), in this order, each only when its rule applies:
  - **Recovery and the strain target:** a scored morning with its target. "Good day to push" (green), "Keep it moderate" (yellow) or "Take it easy today" (red): "Recovery is 82 and form is +4. Aim for strain 14–18." Form is left out while fitness is 0. Links to Recovery.
  - **Muscles to rest:** a muscle under readiness 40. Titled with the lowest two; the lowest one's readiness, its last session's day and the day it is ready (readiness 80 at today's rate). Links to Train.
  - **Fuel to go:** today only, with the day's carbohydrate and protein targets (they need a weight) and intake: the one furthest under the bottom of its target, with the grams to reach it.
- **Recovery, "Things that moved it"** (`RecoveryDay.factors`):
  - **Alcohol:** the morning's check-in answer. Once there are 2 earlier drinking mornings and 2 dry mornings with HRV, HRV after the latest drinking nights (up to 4) against the mean of the dry ones: "cut HRV 14%" from a 1% drop (hurt when there were drinks), else "didn't lower HRV".
  - **Last meal:** the last food entry with a known time before the night's bedtime; helped from 2 hours before bed (Fuel's timing rule), hurt within them.
  - **Hard day:** the hardest of the 3 days before with strain 14 or more; felt when the morning isn't green.
- **Recovery, the last 7 days** (`RecoveryDay.history_note`), from 3 scored mornings: the lowest yellow or red morning and what came before it (hard days among the two before, a night short of its need, drinks and illness from the check-in), or that every scored morning was green.
- **Strain** (`StrainDay.target_note`): with a target, how far the strain is under, within or over it.
- **Sleep, consistency** (`SleepDay.consistency_note`), from 3 bedtimes in the week: the latest bedtime against the week's usual (circular mean), named from 45 minutes later, with that night's shortfall against its need and the next morning's recovery; else how close the bedtimes stayed to the usual.
- **Sleep, overnight** (`SleepDay.overnight_note`): the night's resting heart rate (bpm) and HRV (%) against the baselines recovery judges them by.
- **Train, the next routine** (`NextRoutine.advice`): its primary muscles that are ready (80), those that need until a day, and a lighter session when one is under 40.
- **Train, hard sets** (`WeeklySets.note`), once a set counts this week: the groups under the growth range with the sets that reach it by Sunday, and those past its top.

## Fitness trend

Fitness, fatigue and form with VO2max and aerobic efficiency (model doc, "Score definitions").

The **training-load state** (`TrainingLoad.state`, the badge on Strain's training load card) comes from the weekly ramp (fitness on the date minus 7 days before) and the date's form, checked in this order:

- **Overreaching:** form below −30, or fitness rising more than 8 a week.
- **Building:** fitness rising 2 to 8 a week.
- **Maintaining:** fitness changing by less than 2 a week either way (−2 itself counts here).
- **Detraining:** fitness falling more than 2 a week.

No state while fitness is 0, and none with under 8 days of history unless form alone says Overreaching. Every threshold (−30, 8, 2, −2) is a setting with a default. Computed in `apps/backend/src/load_state.rs`. Why these thresholds: [training-science.md, Training load](../training-science.md#training-load).

## Zones

Per sport and per user, versioned by date so past workouts keep the zones they were recorded with. The kinds are heart rate for running, cycling and every other sport (each keeps its own thresholds), run pace, power and swim pace. Computed in `apps/backend/src/zones.rs`.

| Type | Methods | Default |
| --- | --- | --- |
| Heart rate (running, cycling, other) | % LTHR (Friel), % HR reserve (Karvonen), % max HR, Garmin's, custom | % LTHR: Z1 < 85, Z2 85–89, Z3 90–94, Z4 95–99, Z5 ≥ 100 |
| Run pace | % of threshold pace | Z1 > 129%, Z2 114–129, Z3 106–113, Z4 99–105, Z5 < 99 |
| Power | Coggan, % FTP | Seven levels: Z1 ≤ 55, Z2 56–75, Z3 76–90, Z4 91–105, Z5 106–120, Z6 121–150, Z7 > 150 |
| Swim pace | Offsets from CSS | Z1 slower than CSS + 18 s per 100 m, then + 7, + 3 and − 2 |

- **Boundaries.** Each zone starts at its share of the threshold, rounded half to even (as tri-planner rounds), and the zone before ends one beat or watt below it. Power zone 2 starts at 56% of FTP, zone 3 at 76%, and so on. % HR reserve: zone 1 from 50% of the reserve above resting heart rate, then 60, 70, 80 and 90%. % max HR: the same shares of max HR. Garmin's and custom zones are four boundaries, where zones 2 to 5 start.
- **Paces** are continuous, so neighbouring pace zones share their boundary: zone 1 is slower than the first, zone 5 faster than the last. Run paces are stored per km and shown in the user's unit.
- **Thresholds** per kind: LTHR, max HR and resting HR for heart rate; threshold pace; FTP; CSS. Each carries its source (manual, Garmin, test, race, workout) and the date it was measured. A kind without the thresholds its method needs has no zones and says which it is missing.
- **Versions.** Saving a kind's zones starts a version on a date; a day reads the latest version that starts on or before it, so a change never rewrites history. Saving again on the same date replaces that day's version.

Thresholds come from Garmin detections, tests (`threshold_tests.py`), races or manual entry; a new value implied by a workout (a 5-minute power best, a faster LTHR) is suggested, never applied without the user. An accepted suggestion starts a new version with the new threshold, keeping the kind's method and its other thresholds. A newer suggestion for the same threshold replaces a pending one, a value already in use isn't suggested, and neither is the value the latest suggestion of that threshold from the same source had (pending, accepted or dismissed), so a value seen on every sync is suggested once. With "Update from Garmin" off, values from Garmin aren't suggested and pending ones from Garmin are dismissed.

**Garmin's zones.** Each Garmin sync reads the watch's heart rate zones (LTHR, max and resting heart rate, and where zones 2 to 5 start), for running and cycling their own, else the watch's default ones, and the default ones for every other sport (Garmin's swimming zones have no kind). The user's own set-up always wins (`apps/backend/src/garmin/zones.rs`):

- A heart rate kind the user never set up gets a version from Garmin, starting on the first date the sync asked for (8 weeks back on the first sync), so the synced history is scored with it: the watch's thresholds (source Garmin) and, when it sends all four floors, ascending, its boundaries with Garmin's method; otherwise the default method.
- A kind set up with Garmin's method follows the watch: new floors start a new version on the sync's date (UTC), keeping the kind's thresholds.
- Any other kind keeps its set-up; a new LTHR or max HR from the watch is suggested, as above.

**Estimates.** The zones screen also shows, on the date asked for (without one, up to today), what it doesn't set zones from (`apps/backend/src/zones/estimates.rs`); each is left out, saying what it lacks, without its data:

- **Weight:** the trend weight the fuel targets use: the latest believable (20–300 kg) trend in the 14 days up to the date, MacroFactor's trend where it sent one, else the average of the week's weigh-ins (MacroFactor's weight of a day before the phone's, outliers left out). Its source is the latest weigh-in the trend reads: MacroFactor, Health Connect or HealthKit, with the app that wrote a phone weigh-in.
- **W/kg:** the FTP in effect on the date over that weight, two decimals.
- **Critical speed:** `d = CS × t + D′`, fitted by least squares to the best 400 m, 1 km, mile and 5 km (as the pace curve counts them) in the runs of the 90 days up to the date. It needs at least three of those distances, and a CS of 1.5–7 m/s with a D′ of 10–1000 m; otherwise it is missing. See [training-science.md](../training-science.md), "Zones and tests".

tri-planner's five-zone table (`zones.py`: bike power at 55, 75, 90 and 105% of FTP, or bike heart rate at 68, 83, 94 and 105% of threshold heart rate) is ported as it is, for parity with its fixtures; Pulse's zones above replace it in the app.

## Workout metrics

Shown when the recording has the data (the model doc's "Workout views and metrics by type" lists each section): NP, IF, TSS, variability index, efficiency factor, power and pace curves, aerobic and power:HR decoupling, time in zone, splits, running dynamics, recovery HR at 60 and 120 s (compared within the same sport), training effect, muscle load, energy and carbs used (the last three in What a workout did, below).

Computed from the activity's parsed FIT file (`apps/backend/src/workout_metrics.rs`) and the zones in force on its local date, so a past workout keeps the zones it was recorded with. Training is the recording's seconds with each record held until the next; a gap of more than 10 s between records, a timer pause and anything after the workout ends (where the timer stopped for good, or the session's end) are left out.

- **NP, IF, TSS:** scored as the day's load scores the activity (Training load, above), against the thresholds in the zones: FTP from the power zones, threshold pace and CSS from the pace zones, LTHR and resting heart rate from the sport's heart rate zones. IF follows TSS's method: NP / FTP, speed (grade-adjusted on foot) / threshold speed, speed / CSS speed, or the heart rate reserve share. No IF or TSS when only duration × effort would score it.
- **Variability index:** NP / average power.
- **Efficiency factor:** NP / average heart rate with power; else metres per minute (grade-adjusted on foot) / average heart rate.
- **Decoupling:** the training split in two halves of equal time; output per beat in each (moving speed for pace:HR, power for power:HR), and how much less the second half bought: (first − second) / first, in percent. At least 20 minutes of training.
- **Power curve:** the best average power over 1, 5, 10, 15 and 30 s, 1, 2, 5, 10, 20 and 30 min, 1, 1.5 and 2 h, as long as the recording allows.
- **Pace curve:** the fastest 400 m, 1 km, 1 mile, 5 km, 10 km, half and full marathon on foot, and 100, 200, 400, 800 and 1500 m in the water, in seconds of training.
- **Time in zone:** each second with a value counted in its zone: heart rate in the sport's heart rate zones, power in the power zones (rides), moving pace in the run or swim pace zones. A value between two whole-number zones (151.5 bpm) counts in the lower; a pace on a shared boundary counts in the slower zone. A kind never set up, or lacking its threshold, is listed as missing.
- **Splits:** by kilometre or mile (the user's unit) of the distance stream, timer time, with average heart rate, power and cadence and the ascent and descent; a last split under 50 m is left out. The laps the watch recorded are kept as they are, with average power as a share of FTP.
- **Recovery HR:** the last heart rate of the workout against the reading nearest 60 and 120 s after it ends (within 5 s), from the records the watch keeps after the timer stops. The usual drop for a sport is the median of its earlier drops: the latest 10 earlier workouts of the sport that recorded one, in the 90 days before, and only once 3 of them did. The workout detail (`GET /api/v1/workouts/{id}`) shows it next to the workout's own.
- **Streams and route** (`GET /api/v1/workouts/{id}/streams`, `apps/backend/src/workout_streams.rs`): the charts' heart rate, power, speed, pace, cadence, elevation and distance over the same seconds of training, each the mean over equal stretches (at most 300 per stream; distance the furthest reached), a stretch without a value left out (pace below 0.5 m/s is a stop). The map's route is simplified to at most 500 points (Douglas–Peucker at 2 m, and a point at least every 30 s, both doubled until it fits); each point carries the means of the stretch since the point before, and the heart-rate and pace zones they fall in, counted as time in zone counts them.
- Each metric the recording or the set-up can't give is listed as missing: no heart rate, power or distance, no threshold, too short to decouple, no heart rate after the end.

## What a workout did

The workout detail (`GET /api/v1/workouts/{id}`) also says what the workout did to the user, computed with its day's scores as they stand now (`apps/backend/src/workout_effect.rs`, read by `apps/backend/src/workouts.rs`). Every constant is a setting with a default.

- **Strain:** the workout's own strain is its TSS alone on the strain scale (Strain, above), as the day screens show each activity. What it **added** to its day is the day's strain so far less the day's strain without the workout's TSS, so on a day with nothing else it is the same number, and on a busy day it is less (the scale flattens).
- **TRIMP** (Banister 1991): Σ over the seconds of training of minutes × HRr × 0.64 × e^(1.92 × HRr), where HRr = (HR − resting) / (max − resting), held within 0–1, from the resting and max heart rate of the sport's heart rate zones on the workout's date. Seconds without heart rate add nothing. 0.64 and 1.92 are Banister's coefficients for men; women's are 0.86 and 1.67 (Morton, Fitz-Clarke and Banister 1990). Pulse has no sex setting yet, so one pair is the default for everyone. Without heart rate, resting or max heart rate there is no TRIMP, and it says which is missing.
- **Performance condition:** Garmin's own, read from the FIT file's records (the record message's undocumented field 90, −20 to +20), from a few minutes in: the first reading and the last, with their times from the start.
- **Muscle load:** each muscle's readiness (Muscle readiness, above) just before the workout started against its readiness at its end, where its sets or its cardio land. Muscles that lost under half a point aren't listed; the largest drop comes first, with the muscle's band at the end. A run without a distance, a ride without time in zone or an exercise not mapped to muscles loads nothing and is named.
- **Carbohydrate and fat:** the workout's energy (the richest recording's, else the FIT file's) split by the share of energy from carbohydrate at its intensity. The intensity is the average heart rate as a share of the heart rate reserve, which tracks the share of VO2 reserve (Swain and Leutholtz 1997), else IF × 0.85 (threshold taken as about 85% of VO2max: judgment). The carbohydrate share follows the crossover of fuel use with intensity (Brooks and Mercier 1994), read from Romijn et al. 1993: 10% at 25% of VO2max, 50% at 65%, 72% at 85% and 90% at 100%, linear between and held flat beyond. Carbohydrate gives 4 kcal/g and fat 9 kcal/g.
- **Glycogen after:** full stores are 8 g per kg of body weight, muscle and liver together (resting muscle glycogen in trained people, Areta and Hopkins 2018, is about 400–500 g in a 70 kg person, and the liver holds about 80–100 g, Gonzalez et al. 2016), and the workout's carbohydrate comes off them, as a percentage of full. It starts from full: what was eaten before and during isn't counted, so it is an estimate of what the workout used, not a measurement. No weight, or no intensity, means no estimate.
- **Fluid loss:** about 80% of the energy used leaves as heat (gross efficiency is about 20%), and sweat carries off the share of it that evaporation does, at 2.43 kJ per gram of sweat: sweat rate follows the heat that must be lost by evaporation (Gagnon, Jay and Kenny 2013). That share is 50% at 10 °C or cooler and 100% at 35 °C or warmer, linear between (judgment: in the cold more heat goes by convection, and above skin temperature only evaporation is left; ACSM, Sawka et al. 2007). The temperature is the recording's mean; without one it is 20 °C and the estimate says the temperature is missing. A wrist sensor reads warmer than the air, so the estimate errs high. It needs only the energy.
- **Missing inputs:** each estimate is left out without its inputs and the response names them: `energy` (no estimate at all), `intensity`, `weight`, `temperature`.

Sources: Banister EW (1991), Modeling elite athletic performance, in MacDougall JD, Wenger HA, Green HJ (eds.), Physiological testing of the high-performance athlete, Human Kinetics, 403–24. Morton RH, Fitz-Clarke JR, Banister EW (1990), Modeling human performance in running, J Appl Physiol 69(3):1171–7. Swain DP, Leutholtz BC (1997), Heart rate reserve is equivalent to %VO2 reserve, not to %VO2max, Med Sci Sports Exerc 29(3):410–4. Brooks GA, Mercier J (1994), Balance of carbohydrate and lipid utilization during exercise: the "crossover" concept, J Appl Physiol 76(6):2253–61. Romijn JA et al. (1993), Regulation of endogenous fat and carbohydrate metabolism in relation to exercise intensity and duration, Am J Physiol 265(3):E380–91. Areta JL, Hopkins WG (2018), Skeletal muscle glycogen content at rest and during endurance exercise in humans: a meta-analysis, Sports Med 48(9):2091–102. Gonzalez JT et al. (2016), Liver glycogen metabolism during and after prolonged endurance-type exercise, Am J Physiol Endocrinol Metab 311(3):E543–53. Gagnon D, Jay O, Kenny GP (2013), The evaporative requirement for heat balance determines whole-body sweat rate during exercise under conditions permitting full evaporation, J Physiol 591(11):2925–35. Sawka MN et al. (2007), ACSM position stand: exercise and fluid replacement, Med Sci Sports Exerc 39(2):377–90. Evidence: good for the relationships; the constants and the temperature line are judgment, which is why each is a setting.

## Menstrual cycle (opt-in)

Off by default; turned on in Settings by the user. Sources: Health Connect / HealthKit cycle data, or periods logged in Pulse, plus symptoms in the check-in.

- **Phase** estimated from period start dates (follicular, ovulation window, luteal, menstruation), with the cycle length learned from the user's own history.
- **Baselines by phase:** resting HR usually rises and HRV falls in the luteal phase. Once 3 cycles are recorded, recovery compares each morning with the baseline for the same phase, so an expected luteal change isn't scored as poor recovery. Before that, the morning shows "luteal phase: resting HR often runs higher" as context.
- **No prescriptive training changes by default:** evidence for phase-based training is weak and mixed. Pulse shows phase and symptoms next to recovery and lets the user note how training felt; learned correlations (v3) may then show personal patterns.
- **Privacy:** stored encrypted per user, never in logs, never in a notification's text, excluded from any admin view, deletable on its own.
  - **Encryption:** the same scheme as per-user secrets (architecture.md, Multi-user): XChaCha20-Poly1305 with the server key, the user id and the kind `cycle` bound as associated data, stored as `v1:<key id>:…`. This covers the check-in's cycle answers and the menstruation samples from Health Connect / HealthKit.
  - **No server key:** if the server has no key file, cycle tracking can't be turned on and cycle data is refused, so it's never stored in plain text.
  - **Opt-in:** cycle data is accepted only while the user's cycle tracking setting is on. "Delete all cycle data" removes the check-ins' cycle answers and the menstruation samples.
