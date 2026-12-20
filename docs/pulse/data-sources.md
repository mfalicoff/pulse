# Data sources

Every source is optional. With none, Pulse still works from check-ins and routine taps; each score says what it is missing.

| Source | How it reaches Pulse | What it gives |
| --- | --- | --- |
| Garmin | `pulse-api` polls Garmin's **Personal API** with the user's own key (hourly; tri-planner's `garmin.py` is the reference) | Activities with FIT files (GPS, HR, power, pace, laps, running dynamics), daily HRV, sleep with its stages, window and naps, each night's stage timeline, lowest heart rate (and when) and breathing rate, resting HR, body battery, stress, steps, SpO2, VO2max per sport, heart rate zones (LTHR, max and resting HR, zone floors) |
| Health Connect (Android) / HealthKit (iOS) | The Flutter app reads the phone's store and uploads to `POST /api/v1/health/samples` | Food from MacroFactor (with times), weight and body fat, exercise sessions written by MacroFactor Workouts (no sets), menstrual cycle, steps and sleep as fallbacks when there is no Garmin |
| MacroFactor Workouts | Session through Health Connect / HealthKit; muscles and sets from a **routine tap** | See "Strength workouts" below |
| MacroFactor exports | Upload of the `.xlsx` export or the Workout Log CSV in the app (`POST /api/v1/imports/macrofactor`, ported from tri-planner's `macrofactor.py`) | History backfill: nutrition days, real sets with weight, reps and RIR, leg sets per day. Re-importing replaces the days the file covers. Never required |
| Check-in | The app | Soreness by region, energy, alcohol, illness, cycle symptoms |
| intervals.icu | `pulse-api` with the user's key (ported from tri-planner's `send_workouts.py`) | Sends planned workouts to the Garmin watch (v2). See "intervals.icu" below |

## Garmin

- One Personal API key per user, pasted in Connect → Garmin, stored encrypted. The key expires: the app warns 14 days before, as tri-planner does.
- The key is checked with Garmin before it is saved. Disconnecting deletes the key; the activities and days already synced stay until the account deletes them.
- The sync runs hourly per user on the job scheduler (`garmin_sync`), and when the app asks (`POST /api/v1/garmin/sync`, on opening). First sync: 8 weeks back. Later syncs: since the last sync with 2 days of overlap, never more than 8 weeks back, so one run stays bounded after a long pause. Dates are UTC and every sync reaches tomorrow, since the watch's calendar date can be ahead of UTC. Every activity stored once per Garmin id, its FIT file downloaded once. A daily metric a later sync brings fills or replaces the stored one; a metric it lacks keeps the stored value.
- Each sync also reads the watch's heart rate zones into the user's zones, never over the user's own set-up: a heart rate kind never set up gets Garmin's zones, one on Garmin's method follows the watch, and a new LTHR or max HR is otherwise only suggested ([scoring.md, Zones](scoring.md#zones)).
- A key that is a JWT carries its expiry: Pulse records it on each sync and the Connect screen warns 14 days before (`GET /api/v1/garmin`). An expired key stops the sync (`key_expired`) without calling Garmin.
- FIT files are parsed in Rust (`fitparser`) for streams, laps and the workout views (scoring.md): sessions (one per sport in a multisport file), laps, per-second streams (heart rate, power, speed and pace, GPS, cadence, altitude, temperature, running dynamics) and timer pauses. Cadence is steps per minute on foot and revolutions per minute on a bike. The raw file is kept in the user's files folder and parsed again when the parser changes; the device's own NP, IF and TSS are kept for comparison only, since Pulse computes its own.
- Recovery heart rate needs the HR stream after the last effort: the best data is a recording kept running for 2 minutes after the effort. Otherwise Pulse uses the all-day heart rate after the activity, sampled less often, and marks the value approximate.

## intervals.icu

Pulse doesn't read from intervals.icu: it writes the plan to it, and intervals.icu passes each workout on to a Garmin watch connected there.

- One intervals.icu API key per user (intervals.icu, Settings, Developer settings), saved with `PUT /api/v1/intervals/key`, stored encrypted and shown only by its last 4 characters. intervals.icu checks it on the first send: a refused key fails the send (`intervals_key_rejected`) and the last send says so.
- The send (`workout_send`) runs daily per user, at once after every week solve (so after every re-plan) and after the key is saved, and when the app asks (`POST /api/v1/intervals/send`). It creates on the intervals.icu calendar every swim, bike, run and brick placed in the next 7 days (a brick as two workouts, a session on the commute as one per leg), updates the ones that moved or changed and any later one already sent, removes the ones the re-plan dropped, and leaves the rest alone. Strength isn't sent. Each workout's steps are held to power, pace or heart rate by the thresholds in force today, race-pace steps to the race effort the planner gave the session, and long sessions carry the fuelling sentence at today's body weight. The forecast doesn't reach the solves yet, so no session is treated as hot.
- A refused key or an unreachable server stops the send and marks the rest failed; any other failure marks only its workout, and the next send tries again. `GET /api/v1/intervals` shows the last daily send: how many of the next 7 days' workouts are on the calendar as planned, and the first failure.
- One planned session can be sent now from its detail (`POST /api/v1/plan-weeks/{week_start}/sessions/{id}/send`), whatever its day ahead; the daily send keeps it up to date afterwards. Each planned session shows what intervals.icu holds of it (`PlannedSession.watch`).
- Without intervals.icu, a planned session's workout downloads as a FIT workout file (`GET /api/v1/plan-weeks/{week_start}/sessions/{id}/fit`, ported from tri-planner's `fit_workout.py`) to copy to the watch over USB into `/GARMIN/NewFiles`; a brick or a commute session is a zip of one file per workout.
- Disconnecting (`DELETE /api/v1/intervals/key`) first removes the workouts sent for today on, since nothing would keep them up to date any more; past days stay as the record of what was planned. What couldn't be removed is named, for the user to delete on intervals.icu.

## Health Connect and HealthKit

The app asks only for the types it uses, explains each on the Connect screen, and works with any subset granted.

| Data | Health Connect | HealthKit | Used for |
| --- | --- | --- | --- |
| Food | `NutritionRecord` (time, meal type, energy, protein, carbs, fat, fibre, alcohol) | Dietary energy, protein, carbohydrates, fat, fibre samples | Fuel score, energy balance, meal timing, glycogen estimate |
| Weight, body fat | `WeightRecord`, `BodyFatRecord` | Body mass, body fat percentage | Trend weight, W/kg, protein targets |
| Workouts | `ExerciseSessionRecord` | `HKWorkout` | Detecting MacroFactor Workouts sessions (and any workout not on Garmin) |
| Menstrual cycle | `MenstruationPeriodRecord`, `MenstruationFlowRecord` | Menstrual flow, cycle tracking samples | scoring.md, "Menstrual cycle" |
| Steps, sleep | `StepsRecord`, `SleepSessionRecord` | Step count, sleep analysis | Only when the user has no Garmin |

- Food timestamps: each nutrient sample carries a time, either when it was logged in MacroFactor or when it was synced. That is accurate enough for meal timing (protein spread, food close to bed). A sample whose time is exactly the sync time for many entries at once is treated as "time unknown" and left out of timing rules. Concretely, food entries from one source that share one exact instant are all "time unknown" when there are 6 or more of them, or 2 or more across different meal types (breakfast, lunch, dinner, snack). One meal of a few foods logged together keeps its time. The server decides this again for every instant an upload touches, so an entry added, edited or deleted later can change it.
- Uploads are batched and idempotent (`POST /api/v1/health/samples`): each sample carries its platform record id, and the server ignores one it already has with the same content and replaces one that was edited; a deleted record is sent as a deletion. One food entry is one sample: on HealthKit the app groups a food's nutrient samples. A malformed sample is skipped and reported back without blocking the rest of the batch.
- Background upload: WorkManager (Android) and BGTaskScheduler (iOS) at least every few hours, and on every app open. iOS may run background tasks rarely; opening the app always catches up.
- Reading: each type is read from an anchor saved after its last uploaded page (Health Connect's changes token, HealthKit's query anchor), so only new, changed and deleted records are sent. The first upload for an account reads the last 30 days, as far back as Health Connect lets an app read without the history permission. When the platform forgets an anchor (Health Connect after 30 days), that window is read again; the server ignores what it already has, but deletions in the gap are missed.
- Health Connect's "awake in bed" sleep stage is sent as `awake`; the contract's `in_bed` is HealthKit's "in bed".
- HealthKit specifics: a food entry is the food correlation, sent with the correlation's id and its nutrients summed. An app can also write nutrient samples with no correlation around them: those are grouped into one food entry per writing app and instant, with an id derived from both, and the whole food is read again and sent again whenever one of its samples is added or deleted, so its entry stays complete however the samples arrive. The app keeps a small index of which food each such sample belongs to, because a HealthKit deletion only names the sample. HealthKit stores sleep as one sample per stage interval, not as a session, so each is sent as a sleep sample with its one stage: a night is all the sleep samples that make it up. HealthKit has no period record, only the flow per day, so `menstruation_period` comes from Health Connect only. HealthKit hides whether reading a type was allowed: a type the user turned down reads as empty. The background upload is a BGTaskScheduler app refresh task, run when iOS sees fit; opening the app always uploads too.

## Strength workouts (MacroFactor Workouts)

MacroFactor Workouts is the user's only lifting log; Pulse never asks for sets to be typed. MacroFactor has no public API and, since May 2026, rejects sign-in from third-party clients, so sets can't be read automatically.

1. **The session:** MacroFactor Workouts writes the session (start, end, type, usually the workout's name) to Health Connect / HealthKit. Garmin adds one too if the watch recorded it. Pulse merges the two into one strength activity (same day, overlapping times).
2. **The routine:** the user's routines (name, exercises, template sets and reps, copied once from their MacroFactor program) are kept in Pulse. Each exercise maps to muscles with weights (scoring.md).
   - If the session's title equals a routine's name (ignoring case and repeated spaces; any of its recordings' titles), Pulse links it without asking.
   - Otherwise Pulse asks "Which routine?" with the two likeliest — notifications.md. They are ranked by the program rotation when the user set one (the routine due in it first), then by the order the sessions follow (how often each routine followed the routine of the last linked session), then the weekday (how often each was done on that weekday), then how long since each was done (one never done first, the last one done last), over the linked sessions of the 8 weeks before; the plan's strength session for the day joins the ranking once Pulse plans training (v2).
   - **The program rotation** is the routines the user does in turn, in order, chosen on each routine ("In the rotation"; `in_rotation` on `PUT /api/v1/routines/{id}`). A routine put in it goes last; one taken out or deleted closes the gap. The routine due is the one after the routine of the latest linked session that was in the rotation (after the last, the first), or the first when none was; a session of a routine outside the rotation doesn't move it. The routines list (`GET /api/v1/routines`) gives each routine's place, the date it was last done (its latest linked session, in the last 365 days) and the next routine, as Train ranks it.
   - The user's pick overrides the title and replaces an earlier pick. It is kept with the recording it was picked for, so it stays with the session when another source's recording joins it later. Deleting a routine deletes its picks (`GET /api/v1/strength-sessions`, `PUT /api/v1/strength-sessions/{id}/routine`).
3. **Fatigue from a template:** each template set counts as a hard set at its routine exercise's RIR, or an assumed RIR of 2 when the routine sets none, scaled by the session's real length against the routine's usual length (clamped 0.7–1.3; unscaled when the routine has no usual length). Readiness from a template is marked "estimated".
4. **Real sets, when available:** importing the Workout Log replaces the template sets of the sessions it covers, so history becomes exact (e1RM, volume).

An unknown exercise is mapped to muscles once, by the user, from a picker: either as the same as a catalogue exercise, or with its own muscles. Exercise names match ignoring case, punctuation and word order ("Bench Press (Barbell)" is "Barbell Bench Press"), so the mapping serves every routine that names the exercise. A routine's name is unique per user, ignoring case.

## Merging sources

- One activity per real session: overlapping recordings of the same sport merge (tri-planner's `matching.distinct` is the reference); the richer source (FIT with streams) wins for each field.
  - Two recordings are one session when they share a sport (for other activities, the source's type) and overlap by at least half of the shorter one. A run saved in two parts, one after the other, stays two.
  - Each field (start and length, name, distance, heart rate, power, calories, offset) comes from the richest recording that has it: a FIT file with streams first, then a real start time over an imported one, then power, heart rate and the longer recording. Each value names its source, and the activity lists every recording of it.
  - A multisport activity whose swim, ride and run legs were recorded too counts as its legs.
  - A workout imported from MacroFactor has no time of day (local noon), so it joins a strength session another source recorded the same local day, filling only what that session lacks (its sets stay its own). Two imported workouts are never one session.
  - The merge runs when activities are read (`src/activities.rs`), never stored, so each source's own recordings stay as they came and a later sync or import shows at once.
- Nutrition: when Health Connect / HealthKit and an export both cover a day, the most recent source for that day wins as a whole day, never field by field.
- Every stored value keeps its source, shown in the UI where it matters ("from Garmin", "estimated").
