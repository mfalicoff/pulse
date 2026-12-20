# apps/backend

Guide for `pulse-api`, the Rust backend. Read the root [AGENTS.md](../../AGENTS.md) first; its rules apply here too.

`pulse-api` is the only service the app talks to: axum on tokio, sqlx on SQLite (Postgres later). It owns every table and the accounts, devices and sessions. It runs the per-user sync jobs (the Garmin Personal API, sends to intervals.icu) and takes in phone health uploads, MacroFactor imports, routine taps and check-ins. It computes the scores (load, recovery, strain, sleep, fuel, muscle readiness, zones, workout metrics) and serves `/api/v1`. It calls `pulse-planner` (`apps/planner`) over the internal planner contract. See [architecture.md](../../docs/pulse/architecture.md).

## Commands

Run from `apps/backend`:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                               # unit, repository and API tests; the database tests on SQLite and on Postgres
scripts/sqlx-prepare.sh --check          # the query cache in .sqlx matches the queries and the migrations
```

All of them must pass before you push. The database tests always run on SQLite; they also run on Postgres when `PULSE_TEST_POSTGRES_URL` names a server they can create databases on (one per test, dropped at the end), for example:

```bash
podman run -d --rm --name pulse-pg-$USER -e POSTGRES_USER=pulse -e POSTGRES_PASSWORD=pulse -p 127.0.0.1:55432:5432 postgres:17-alpine
PULSE_TEST_POSTGRES_URL=postgres://pulse:pulse@127.0.0.1:55432/pulse cargo test
```

Pick a free port: other sessions share the machine. In CI (`CI` set) a missing `PULSE_TEST_POSTGRES_URL` fails the tests instead of skipping Postgres. If this machine can't run Postgres (no Docker or Podman, for example), say so in the pull request; CI runs it (`tests.yml`, "Backend").

After adding or changing a query or a migration, run `scripts/sqlx-prepare.sh` and commit `.sqlx` (see [Database](#database)). It needs no `sqlx-cli`.

Run the server locally with `PULSE_PLANNER_URL=http://localhost:8000 cargo run` (the planner's address outside compose). It listens on `0.0.0.0:8080` and creates `pulse.db` in the working directory unless configured otherwise.

## Layout

| Path | What |
| --- | --- |
| `Dockerfile` | `pulse-api`'s image (with `sqlite3` and `curl` for the backups and the health check), built for amd64 and arm64 by `.github/workflows/images.yml` and run by `deploy/compose.yaml` ([deploy/README.md](../../deploy/README.md)) |
| `src/main.rs` | Start-up: configuration, logger, listener, graceful shutdown on Ctrl-C and SIGTERM |
| `src/config.rs` | `Config`, read once from environment variables and files |
| `src/app.rs` | `AppState` (database pool, HTTP client), `routes` (every operation, recorded as it is added) and `router`: the routes, the fallbacks and the middleware |
| `src/request_id.rs` | The request id middleware: one `request` span per request and a `request finished` line |
| `src/logging.rs` | The JSON logger |
| `src/error.rs` | `ApiError`, the `Error` body of `contracts/openapi.yaml` |
| `src/health.rs` | `/healthz` and `/readyz` |
| `src/db.rs` | The pool, the migrations, `now_ms()` and the checked query macros `query!`, `query_as!`, `query_scalar!` |
| `src/server_settings.rs` | Server-wide settings (key and value), the first repository |
| `src/fit.rs` | FIT parsing with `fitparser`: an activity's sessions, laps, per-record streams (heart rate, power, speed and pace, GPS, cadence, altitude, temperature, running dynamics, Garmin's performance condition) and timer pauses, as `ParsedFit`. `PARSER_VERSION` goes up whenever its output changes |
| `src/garmin.rs` | The Garmin Personal API client (`Garmin`, in `AppState`): the key exchanged for a bearer token kept in memory per key, the activity list, FIT files out of their ZIP, the daily metrics (HRV, sleep, resting HR, body battery, stress, steps, SpO2, VO2 max) and heart rate zones. Errors (`GarminError`) carry a status at most and map to job error codes (`key_expired`, `key_rejected`, `rate_limited`, …) |
| `src/garmin/sync.rs` | The Garmin sync job (`garmin_sync`, hourly per user): 8 weeks back the first time, then from 2 days before the last date reached (never more than 8 weeks), through tomorrow (UTC); each activity stored once per Garmin id with its FIT file downloaded once (`garmin:<id>` in `activity_fit_files`), the daily metrics, and the key's expiry (`KeyExpiry`: the warning 14 days before; an expired key fails with `key_expired` without calling Garmin). Raises a `garmin` notification once per key when it is about to expire or has expired, and once per streak when the sync has failed for a day |
| `src/garmin/notify.rs` | What a finished sync raises: "Your recovery is ready" with the score and the day's strain target, once per day when the watch's latest night has arrived and recovery has a score, and "which routine?" once per unlinked strength session the watch recorded in the last 24 hours (left to the Android phone when Health Connect recorded it too) |
| `src/garmin/store.rs` | Each user's Garmin data: `garmin_activities`, `garmin_days` (a later sync fills or replaces a metric, never clears one; the night's sleep window and the day's naps included) and `garmin_sync` (the sync's progress and the key's expiry) |
| `src/garmin/handlers.rs` | `/api/v1/garmin`: the connection (the key's last 4, its expiry and warning, the last sync, the history's start), `PUT` and `DELETE /api/v1/garmin/key` (the key checked with Garmin before it is saved; disconnecting keeps the synced data) and `POST /api/v1/garmin/sync` (a sync now) |
| `src/garmin/parse.rs` | Garmin's JSON read as tri-planner's `garmin.py` reads it: activities (`Activity`), days (`DailyMetrics`), heart rate zones |
| `src/activities.rs` | One activity per real session, merged from Garmin, the phone's workouts and MacroFactor's imported workouts when they are read: `distinct` (tri-planner's `matching.distinct`, with its fixtures), `merge` (each field from the richest recording that has it, with its source; an imported workout joins the day's strength session) and `between` (a user's activities by local date, through each source's repository). No table of its own |
| `src/load.rs` | Training load, ported from tri-planner's `load.py`: TSS per activity from the best data it has (power, grade-adjusted run pace, swim pace, heart rate, then duration × effort), a logged or planned session's TSS, normalised power, the FIT summary load reads (`read_fit`), the thresholds an activity is scored against, and fitness, fatigue and form day by day with the acute:chronic ratio and the weekly ramp. Pure functions, no tables |
| `src/load_state.rs` | The training-load state on Strain ([scoring.md, Fitness trend](../../docs/pulse/scoring.md#fitness-trend)): Building, Maintaining, Detraining or Overreaching from the weekly ramp and form, every threshold in `Settings`, with defaults. Pure functions, no tables |
| `src/readiness.rs` | Readiness, ported from tri-planner's `readiness.py`: green, yellow or red from HRV, sleep, resting heart rate and body battery against the user's own baselines (`normal_range`, `seven_day_baseline`, `usual_sleep`), the reason and each signal's text, and Python's `fsum`, `fmean`, `stdev` and `median`. Pure functions, no tables |
| `src/recovery.rs` | Recovery 0–100 on the readiness verdict: weighted z-scores (HRV, resting heart rate, sleep against need, stress), Φ, the verdict's band, the illness and energy-deficit caps and the 14 calibrating days; what is missing. Pure functions, no tables |
| `src/nutrition.rs` | Nutrition targets, ported from tri-planner's `nutrition.py`: the day's carbohydrate band and targets from its planned training (loading before a race, the under-fuelling raise), fuelling during a session, the weight trend and current weight, the resting estimate, energy balance and availability, the under-fuelling window and stale intake. Python's `round` and `%g` where the screens' text needs them. Pure functions, no tables |
| `src/fuel.rs` | The Fuel score ([scoring.md, Fuel](../../docs/pulse/scoring.md)): energy, protein and carbohydrate against the day's targets and meal timing, food entries from health samples (time unknown left out of timing), the parts that drop out and what is missing, provisional during the day. Pure functions, no tables |
| `src/strain.rs` | Strain 0–21, live ([scoring.md, Strain](../../docs/pulse/scoring.md)): 21 × (1 − e^(−TSS/k)) from the day's activities so far and the steps outside them (`steps_outside`, a stretch overlapping an activity keeps its share outside), and today's target from the band of the recovery score. Every constant in `Settings`, with defaults. Pure functions, no tables |
| `src/muscle_readiness.rs` | Muscle fatigue and readiness ([scoring.md, Muscle readiness](../../docs/pulse/scoring.md#muscle-readiness-per-muscle-and-overall)): hard sets from strength sessions (`work_sets`: logged sets but the warm-ups, else the template's, estimated), runs and rides as hard-set equivalents (`Cardio`), effort by RIR, load against the best estimated 1RM, the exercise modifier, decay by muscle size at each day's recovery rate, readiness per muscle with a range for template sets, the overall of the 6 most trained, and what is missing. Every constant in `Settings`, with defaults. Pure functions, no tables |
| `src/workout_effect.rs` | What a workout did ([scoring.md, What a workout did](../../docs/pulse/scoring.md#what-a-workout-did)): Banister's TRIMP, Garmin's performance condition (first and last reading), the muscles whose readiness it lowered, and the fuel estimates (carbohydrate and fat by intensity, glycogen left, fluid lost by temperature) with what is missing. Every constant in `Settings`, with defaults. Pure functions, no tables |
| `src/workout_metrics.rs` | Workout metrics ([scoring.md, Workout metrics](../../docs/pulse/scoring.md#workout-metrics)) from a parsed FIT file and the zones in force on its date: NP, VI, IF and TSS (as `load` scores the activity), efficiency factor, pace:HR and power:HR decoupling, power and pace curves, time in zone, splits, laps, recovery heart rate and what is missing (`compute`, pure); `for_activity` and `for_fit` read the stored file and the zones through their repositories; `sport_of` and `recovery_of` give one recording's sport and recovery heart rate alone |
| `src/activity_files.rs` | Each user's FIT files: the raw file under `PULSE_FILES_DIR/<user_id>/fit/`, the parsed JSON in `activity_fit_files`; save, read, re-parse after a parser change, delete one or all of a user's |
| `src/secret_box.rs` | The server key (`ServerKey`) and the encryption of each user's secrets: XChaCha20-Poly1305, the user id and kind as associated data, stored as `v1:<key id>:<base64>` ([architecture.md, "Secrets per user"](../../docs/pulse/architecture.md#multi-user)) |
| `src/user_secrets.rs` | Each user's secrets (Garmin, intervals.icu) in `user_secrets`: store, list by last 4, reveal for a job, delete one or all of a user's |
| `src/health_samples.rs` | Each user's samples from Health Connect and HealthKit (food, weight, body fat, workouts, the menstrual cycle, steps, sleep) in `health_samples`, one row per platform record: the idempotent batch apply, the "time unknown" food rule, and reads by kind and time |
| `src/health_samples/handlers.rs` | `POST /api/v1/health/samples`: the envelope checks, and each sample read and checked on its own, a bad one rejected without blocking the batch |
| `src/account_data.rs` | Everything a user owns, as a whole: `USER_TABLES` (every table with `user_id`, and whether the export carries it), the export's reads and the account delete (every row in one transaction, then the user's files folder) |
| `src/account_data/export.rs` | The export archive: a zip with `pulse-export.json` (the contract's `AccountExport`) and the raw files under `fit/`, written to an unnamed temporary file in the files folder |
| `src/account_data/handlers.rs` | `GET /api/v1/me/export` and `POST /api/v1/me/delete` (the password asked again; the admin only as the last account) |
| `src/exercises.rs` | Exercises and the muscles they train: the 16 muscles, roles and their weights (1.0, 0.5, 0.25), the modifier, name matching (`exercise_key`), each user's own exercises in `custom_exercises` (an exercise the catalogue doesn't know, mapped once), and `Resolver`, which finds the exercise a routine exercise means |
| `src/exercises/catalogue.rs` | The built-in exercise catalogue, shared by every user and never stored. A catalogue id never changes once released |
| `src/exercises/handlers.rs` | `/api/v1/exercises`: the catalogue with the user's own exercises, mapping an exercise, and the routine exercises still unmapped |
| `src/routines.rs` | Each user's routines in `routines` and `routine_exercises`: names unique per user (`routine_key`), exercises in order with template sets and reps |
| `src/routines/handlers.rs` | `/api/v1/routines`: list, create, read, replace and delete, each exercise answered with what it resolved to |
| `src/strength.rs` | Strength sessions and their routines: the routine a session was (the user's pick in `strength_links`, kept against the recording it was picked for, else a recording titled with the routine's name), the two likeliest routines for an unlinked one (rotation, weekday, how long since), the template sets scaled by the session's length (0.7–1.3) and marked estimated, and the real sets of an imported workout that joined it |
| `src/strength/handlers.rs` | `GET /api/v1/strength-sessions?from&to&time_zone` and `PUT /api/v1/strength-sessions/{id}/routine` (the pick, with its `Idempotency-Key`) |
| `src/workout_streams.rs` | The streams and route the detail charts and map draw, from a parsed FIT file's seconds of training (timer time, as the metrics): each stream downsampled to `MAX_STREAM_POINTS` means, gaps and stops left out; the GPS route simplified (Douglas–Peucker at `ROUTE_TOLERANCE_M`, a point every `ROUTE_MAX_SEGMENT_S`, both doubled until it fits `MAX_ROUTE_POINTS`), each point with its stretch's means and heart-rate and pace zones. Location data: never logged. Pure functions |
| `src/workouts.rs` | The workouts the detail screens open: `list` (the merged activities), `find` (a workout by its id or any recording's), and `detail`: its workout metrics, the usual recovery drop for its sport (the median of the latest `USUAL_RECOVERY_MAX` earlier workouts of the sport within `USUAL_RECOVERY_DAYS`) and the watch's values (training effect, running dynamics, energy, ascent, cadence), and what it did (`Effect`), from its day's scores (`days::load` and `Model`): its strain and what it added to the day, TRIMP, each muscle's readiness before and after, and the fuel estimates; `streams`: its streams and route with the zones in force on its date. No table of its own |
| `src/workouts/handlers.rs` | `GET /api/v1/workouts?from&to&time_zone`, `GET /api/v1/workouts/{id}?time_zone&distance_unit` and `GET /api/v1/workouts/{id}/streams?time_zone` |
| `src/check_ins.rs` | Each user's morning check-ins in `check_ins`, one per local date: soreness by region, energy, alcohol, illness, and the cycle part in its own column; save (replacing the day), read a day, list a range |
| `src/check_ins/handlers.rs` | `PUT` and `GET /api/v1/check-ins/{date}`, `GET /api/v1/check-ins?from&to`: the date and answer checks, and the `Idempotency-Key` of the save |
| `src/macrofactor.rs` | MacroFactor's `.xlsx` export and the workout CSV, ported from tri-planner's `macrofactor.py`: daily nutrition, workouts with their sets, leg sets per day, each import replacing its source's days in `imported_nutrition_days`, `imported_workouts`, `imported_strength_sets` and `imported_leg_days` with the summary in `import_summaries`; `without_duplicates` (imported workouts a watch also recorded) and `leg_days` (one source per day). Times through `Zone`, the IANA database built into the binary (`jiff-tzdb`), so offsets match the Python's on every machine |
| `src/macrofactor/xlsx.rs`, `src/macrofactor/csv.rs` | The workbook read as openpyxl reads it (cells, shared and inline strings, date formats and Excel serial days, `<dimension>`), and CPython's `csv.Sniffer` and reader |
| `src/macrofactor/handlers.rs` | `POST` and `GET /api/v1/imports/macrofactor`: the file in base64 with the user's time zone, rejections as `422 import_rejected` with the reason's code, and the last import |
| `src/zones.rs` | Training zones: tri-planner's `zones.py` ported (the five-zone table, paces as `m:ss`, run pace units), and Pulse's zones per kind (heart rate for running, cycling and other, run pace, power, swim pace), each from a method and the user's thresholds, as numbers or what is missing; `check` refuses a bad set-up by field. Pure functions |
| `src/zones/repo.rs` | Each user's zones in `zone_versions` (a kind's set-up from a local date, so earlier days keep theirs), the threshold suggestions in `zone_suggestions` (`suggest` for the jobs that find one, accepted or dismissed by the user) and `zone_preferences` (Update from Garmin) |
| `src/zones/handlers.rs` | `GET /api/v1/zones`, `PUT /api/v1/zones/{kind}`, `POST /api/v1/zone-suggestions/{id}/accept` and `/dismiss`, `PUT /api/v1/zone-preferences` |
| `src/sleep.rs` | Sleep need and the sleep score ([scoring.md, Sleep](../../docs/pulse/scoring.md)): the history (`History`) from Garmin's days (the night, its window and the naps) and the phone's sleep sessions, the need (baseline learned from rest days, strain, debt, naps) and the score's four parts, re-weighted when one is missing. Pure functions |
| `src/days.rs` | The day and score endpoints' assembly ([scoring.md, The day endpoints](../../docs/pulse/scoring.md#the-day-endpoints)): `load` reads everything one date's scores need through the repositories (120 days back), and `Model` computes each activity's TSS, each day's strain, the sleep history, each morning's recovery, Fuel, muscle readiness and training load with the pure score modules; last trained, ready times, weekly sets, the next routine and routine previews for Train. No tables, no SQL |
| `src/days/handlers.rs` | `GET /api/v1/days/{date}` (Today), `/recovery`, `/strain`, `/sleep` and `/train`, each `?time_zone=`: what each screen shows, with the inputs of the insight rules gathered from the day's model |
| `src/insights.rs` | The v1 insight rules ([scoring.md, Insights](../../docs/pulse/scoring.md#insights)): Today's "For you" cards, Recovery's "Things that moved it" and week note, Strain's target sentence, Sleep's consistency and overnight notes, Train's routine advice and hard sets note, each with what it is based on and nothing without its inputs. Pure functions; the sentences carry values, so they are never logged |
| `src/notifications.rs` | Notifications ([notifications.md](../../docs/pulse/notifications.md)): `notifications` (one row per event, `event_key` unique per user so it is raised once; kept 90 days), `notification_deliveries` (which device showed which, so none shows twice) and `notification_settings` (each type on or off, the check-in reminder's time, quiet hours as `HH:MM`). `raise` (nothing for a type turned off), `pending` (per device, the last 3 days, unopened), `delivered`, `opened`, the inbox, and `quiet_until`. Text never carries a health value |
| `src/notifications/handlers.rs` | `GET /api/v1/notifications` (the inbox), `GET /api/v1/notifications/pending?utc_offset_min` (nothing, with `quiet_until`, during the quiet hours), `POST /api/v1/notifications/delivered`, `POST /api/v1/notifications/{id}/opened`, `GET` and `PUT /api/v1/notification-settings` |
| `src/idempotency.rs` | The `Idempotency-Key` of the app's queued writes, per user in `idempotency_keys`: the header's check, and `claim` in the write's transaction (new, a repeat not applied again, or reused with another request), kept 30 days |
| `src/scope.rs` | `UserScope`, the user a repository call acts for. Handlers get one only from `AuthUser`; jobs and tests use `UserScope::system` |
| `src/accounts.rs` | The accounts repository: users, invites, devices, access and refresh tokens |
| `src/auth/` | Authentication: `AuthUser` and `AdminUser` (the extractors a signed-in or admin-only handler takes), Argon2id passwords (`password.rs`), tokens and invite codes (`tokens.rs`), the limits on sign-up, sign-in and refresh and the client's address (`limits.rs`), and the account endpoints (`handlers.rs`) |
| `src/jobs/` | The shared job scheduler (`mod.rs`): the `Job` trait, `registered()` (every job `pulse-api` runs), the staggered schedules, the per-user lock and the run loop; its repository (`repo.rs`, `user_jobs` and `user_job_locks`); and the status endpoints (`handlers.rs`), each user's own jobs and the admin's job health |
| `src/json.rs` | `ApiJson`, the JSON body extractor that refuses a bad body with the contract's `Error` |
| `src/instant.rs` | Instants as RFC 3339 UTC strings for the API |
| `migrations/` | The schema, one `<UTC timestamp>_<name>.sql` per change, applied at start-up |
| `.sqlx/` | The query cache the compile-time check reads, generated by `scripts/sqlx-prepare.sh`. Never edited by hand |
| `scripts/sqlx-prepare.sh` | Regenerates `.sqlx` from a SQLite database built by the migrations; `--check` compares instead |
| `tests/api.rs` | HTTP tests through the router (no listener) |
| `tests/db.rs` | Migrations and repositories, on SQLite and Postgres |
| `tests/load.rs` | `src/load.rs` against every case in `contracts/fixtures/load` (absolute tolerance `1e-9`); a fixture function without a runner fails it |
| `tests/readiness.rs` | `src/readiness.rs` against every case in `contracts/fixtures/readiness` (absolute tolerance `1e-9`); a fixture function without a runner fails it |
| `tests/recovery.rs` | `src/recovery.rs` on invented histories: the band, the caps, calibrating, missing inputs, the sleep need |
| `tests/strain.rs` | `src/strain.rs` on invented days: the curve, steps, live updates, the settings, the target from recovery (capped scores included), steps outside activities |
| `tests/macrofactor.rs` | `src/macrofactor.rs` against every case in `contracts/fixtures/macrofactor` (absolute tolerance `1e-9`), `save` through the repository on SQLite and Postgres |
| `tests/common/xlsx.rs` | A small `.xlsx` writer for invented workbooks in the router tests |
| `tests/activities.rs` | `distinct` against every case in `contracts/fixtures/matching`, `merge` on invented recordings, and `between` through the repositories on SQLite and Postgres with two users |
| `tests/nutrition.rs` | `src/nutrition.rs` against every case in `contracts/fixtures/nutrition` (absolute tolerance `1e-9`); a fixture function without a runner fails it |
| `tests/fuel.rs` | The Fuel score on invented days: the parts and weights, timing with unknown times, missing inputs, provisional scores |
| `tests/zones.rs` | `src/zones.rs` against every case in `contracts/fixtures/zones` (absolute tolerance `1e-9`); a fixture function without a runner fails it |
| `tests/zones_api.rs` | Zones through the router and the repository, on SQLite and Postgres: versions by date, suggestions accepted, dismissed, replaced and ignored, refused set-ups |
| `tests/common/fixtures.rs` | Loading a module's golden cases from `contracts/fixtures/` and comparing a result with the Python's output, naming the JSON path of the first difference |
| `tests/workout_metrics.rs` | Workout metrics on invented recordings (steady and interval rides, a drifting run, pauses, recovery, laps, strength, missing zones), and `for_activity` on SQLite and Postgres with two users and dated zones |
| `tests/workout_streams.rs` | `src/workout_streams.rs` on invented recordings: downsampling, gaps, stops, pauses and the recovery left out, the route simplified and coloured by stretch, the cap on a long route |
| `tests/workouts.rs`, `tests/common/workouts.rs` | The workout list and detail on SQLite and Postgres with two users: a workout found by any recording's id, metrics with splits by the mile, the usual recovery drop over earlier runs (not too old, not later, not another user's), a phone workout without streams, each user's streams and route, what a workout did from its own user's zones and weight (strain, TRIMP, performance condition, muscle load, fuel) and what each estimate misses; and an invented Garmin run with its FIT file (and an invented route) for the router tests |
| `tests/fit.rs`, `tests/activity_files.rs` | FIT parsing and the FIT file store, on synthetic FIT files |
| `tests/garmin.rs` | The Garmin client against a fake Garmin on a local port, with invented keys, tokens and data: the token cache, paging, FIT downloads, daily metrics, errors |
| `tests/garmin_sync.rs`, `tests/common/fake_garmin.rs` | The Garmin sync and the `/api/v1/garmin` endpoints against a fake Garmin (activity list, FIT downloads in a ZIP, HRV and sleep), on SQLite and Postgres: the 8 weeks, the overlap, each file downloaded once, the key's expiry, refused keys, the scheduler |
| `tests/common/fit_writer.rs` | A small FIT encoder that writes invented activities for the tests (`fitparser` only reads). Tests never use a real recording |
| `tests/common/` | Fresh migrated databases per test: a SQLite file, and a Postgres database when `PULSE_TEST_POSTGRES_URL` is set |
| `tests/portable_sql.rs` | The portable SQL lint over `migrations/` and the SQL strings in `src/` |
| `tests/auth.rs` | Accounts, sign-in, refresh rotation and reuse, devices and invites, through the router on SQLite and Postgres |
| `tests/user_secrets.rs` | The secrets repository on SQLite and Postgres, two users: last 4 only, no key, another key, a ciphertext moved to another user's row |
| `tests/isolation.rs` | The two-user isolation tests: one case per operation of `routes`, run on a fresh server with the admin and a member (`common::TwoUsers`); an operation without a case fails the build |
| `tests/scoped_sql.rs` | The isolation lint: SQL only in the repository modules, every query on a table with `user_id` scoped by it, repositories taking `&UserScope`, no handler minting a scope |
| `tests/common/rust_sql.rs` | The SQL string literals of a Rust file, for the two lints |
| `tests/contract.rs` | The handlers against `contracts/openapi.yaml`: the same operations, and one exchange per documented response, each checked against its schema |
| `tests/jobs.rs` | The scheduler with invented jobs and users: staggering, the per-user lock and its lease, outcomes and error codes, timeouts and panics, on SQLite and Postgres |
| `tests/health_samples.rs` | Health sample uploads through the router, on SQLite and Postgres: idempotency, edits, deletions, "time unknown" food, local dates, rejected samples |
| `tests/account_data.rs` | The export and the account delete through the router, on SQLite and Postgres, two users with a row in every user table: the archive's content and what it leaves out, every row and file gone after a delete, the admin's rule, the password check, and `USER_TABLES` against the live schema |
| `tests/routines.rs` | Routines and exercises through the router, on SQLite and Postgres: the CRUD, unique names, mapping an unknown exercise once, picks, the account delete's calls |
| `tests/strength.rs` | Linking, suggestions, template scaling and real sets on invented sessions, then the strength session endpoints through the router, on SQLite and Postgres: title and pick, a retried pick, a deleted routine's picks, an imported workout's sets, refused requests |
| `tests/notifications.rs` | Notifications through the router and the repository, on SQLite and Postgres: settings and defaults, one notification per event, a type turned off, pending per device, delivered and opened, quiet hours, the inbox's pages, a revoked device's deliveries |
| `tests/check_ins.rs` | Check-ins through the router, on SQLite and Postgres: saving and replacing a day, the cycle part, refused fields, ranges, a retried write applied once, keys forgotten after 30 days |
| `tests/sleep.rs` | `src/sleep.rs` on invented nights: the need's parts, each part of the score, re-weighting, calibration, nights and naps from Garmin and the phone, and Garmin's sleep window through the repository on SQLite and Postgres |
| `tests/days.rs` | The day endpoints through the router, on SQLite and Postgres: an invented user with 40 Garmin days and a phone day (night, steps, a run, meals, a weigh-in, a strength session, routines and a check-in), each screen's scores and sentences, a user with no data (and no sentences), refused dates and time zones |
| `tests/insights.rs` | The insight rules on invented values: each sentence, its basis, and nothing without its inputs |
| `tests/logs.rs` | The log format. Alone in its binary: tracing caches which lines are wanted per process, so a test logger shared with other tests can miss lines |

## Configuration

Every setting `X` comes from the variable `PULSE_X`, or from the file `PULSE_X_FILE` names (for secrets mounted by compose). Setting both is refused. An empty value counts as unset. A refused setting stops start-up with a message naming the variable, never its value.

| Setting | Default | What |
| --- | --- | --- |
| `PULSE_BIND` | `0.0.0.0:8080` | The address to listen on |
| `PULSE_DATABASE_URL` | `sqlite://pulse.db?mode=rwc` | A `sqlite:` or `postgres://` URL. It can hold a password, so it is never logged |
| `PULSE_PLANNER_URL` | `http://pulse-planner:8000` | `pulse-planner`'s base URL (`contracts/planner.yaml`) |
| `PULSE_LOG` | `info` | The log filter (`tracing_subscriber::EnvFilter` syntax, such as `info,pulse_api=debug`) |
| `PULSE_READY_TIMEOUT_MS` | `2000` | How long each `/readyz` check, and the database's connection wait, may take |
| `PULSE_FILES_DIR` | `files` | The raw files folder (FIT files, imports), one folder per user inside it. Compose sets `/data/files`, which the backups copy. The account export writes its archive to an unnamed temporary file here |
| `PULSE_SECRET_KEY_FILE` | unset | The server key file: 32 random bytes as base64 (`openssl rand -base64 32`). Only the `_FILE` form is read; setting `PULSE_SECRET_KEY` itself is refused. A malformed or unreadable file stops start-up; a missing one leaves the key unset, and storing or reading a user's secret answers `NotConfigured`. Compose mounts it from `deploy/secrets`, outside the backups |
| `PULSE_GARMIN_URL` | `https://personal.connectapi.garmin.com` | The Garmin Personal API's address. Only tests point it elsewhere |
| `PULSE_AUTH_ADDRESS_BURST` | `20` | Attempts at sign-up, sign-in and refresh together one client address can make at once (1 to 10000) |
| `PULSE_AUTH_ADDRESS_PER_MINUTE` | `10` | How fast those attempts come back after the burst, per minute (1 to 10000) |
| `PULSE_AUTH_ACCOUNT_FAILURES` | `10` | Wrong passwords for one email, within the lockout, that lock its sign-in (1 to 10000) |
| `PULSE_AUTH_ACCOUNT_LOCKOUT_MINUTES` | `15` | The window wrong passwords are counted in, and how long the lock lasts (1 to 1440) |
| `PULSE_TRUSTED_PROXIES` | unset | Comma-separated addresses or CIDR ranges whose `X-Forwarded-For` names the client (Caddy). Unset: the connection's peer is always the client. Compose sets loopback and the private ranges |

A new setting goes in `Config`, this table and its tests.

## Requests, logs and errors

- **Request id.** Every response carries `X-Request-Id`. A client's id is kept when it is at most 64 letters, digits, `-` or `_`; anything else is replaced by a new UUID.
- **Logs** are JSON, one object per line on standard output. Each line inside a request carries `span.request_id`, `span.method` and `span.route`, the route template (`/api/v1/activities/{id}`), never the path or the query. Every request ends with one `request finished` line with `status` and `latency_ms`; `/healthz` and `/readyz` log it at `debug` unless they fail. Log fields name what ran and whether it worked; never put a value from a request, a database row or an error's text in a log line.
- **Errors** are `ApiError`, which renders the contract's `Error` body with the request id: `ApiError::new(status, code, message, &request_id)` with the `RequestId` from the request's extensions. Unknown paths answer `404 not_found` and wrong methods `405 method_not_allowed` in the same body.
- **Health checks.** `/healthz` answers as long as the process serves requests. `/readyz` runs `SELECT 1` on the database and calls the planner's `/healthz`, concurrently, each within `PULSE_READY_TIMEOUT_MS`, and answers `503` naming the failing dependency. Neither needs authentication.

## Accounts and tokens

The rules are in [architecture.md, "Multi-user"](../../docs/pulse/architecture.md#multi-user); changing them is human-only. How they are built:

- **Accounts.** The first account on an empty server becomes the admin: it claims the `admin_user_id` server setting in the sign-up's transaction, so two first sign-ups can't both win. Every later sign-up uses up a live invite. Emails are stored trimmed and lower-cased. Passwords are 8 to 256 characters, hashed with Argon2id (the `argon2` crate's defaults) on the blocking pool; sign-in with an unknown email checks a dummy hash, so it takes as long as a wrong password and answers the same `invalid_credentials`.
- **Tokens** are 32 random bytes (base64url), and invite codes 16 letters and digits in groups of four. All three are stored as their SHA-256 only. Each sign-in is a new device with one access token (15 minutes) and one refresh token (60 days). A refresh uses the refresh token up and replaces both; a used refresh token presented again revokes (deletes) its device and its tokens. Invites last 7 days unless the admin asks for 1 to 30.
- **Handlers** take `AuthUser` (any signed-in user, `401` otherwise) or `AdminUser` (`403` for anyone else), and pass `auth.scope` to the repository. The only lookups that find a user without one are sign-in by email and the token hashes, each marked `// isolation: unscoped, <why>`.

## Sign-in limits

`POST /api/v1/auth/register`, `/sign-in` and `/refresh` take no access token, so `src/auth/limits.rs` limits them before any password is hashed or checked. The limits are in memory (one `pulse-api` serves the server; a restart forgets them) and every value is a setting ([Configuration](#configuration)); architecture.md doesn't set them, so the defaults are conservative choices for a few people on a tailnet:

- **Per client address**, the three endpoints together: a burst of 20 attempts, then 10 a minute (GCRA, exact to the instant).
- **Per account**, sign-in only: 10 wrong passwords for one email within 15 minutes lock that email's sign-in for 15 minutes. A right password clears the count. An email with no account is counted the same way, so the answer never says which emails exist. Devices already signed in keep refreshing: the lock only stops new sign-ins.
- A refused attempt answers `429 too_many_attempts` with `Retry-After` in seconds (`#/components/responses/TooManyAttempts`). The app treats `429` as transient, so a refused refresh never signs a device out.
- **The client address** is the connection's peer, unless the peer is in `PULSE_TRUSTED_PROXIES`; then it is the right-most `X-Forwarded-For` address that isn't a trusted proxy. `main.rs` serves the router with `ConnectInfo`; through the router in tests there is no peer, and every request shares one bucket.
- At most 100 000 addresses and accounts are remembered at once; stale entries go first, and past that a new one is refused (logged at `warn`, never with the address or email).

## Database

- **One code path, two databases.** The pool is sqlx's `AnyPool`, so the same code runs on SQLite and Postgres; `PULSE_DATABASE_URL` picks one. `pulse-api` applies the pending migrations at start-up and stops if they fail; `pulse-api migrate` applies them and exits.
- **Migrations** are `migrations/<YYYYMMDDHHMMSS>_<name>.sql` (UTC now, so parallel branches don't collide). Never edit one that has merged: sqlx refuses a changed migration on a database that applied it. Add a new one instead. A new table that holds user data carries `user_id` (with a foreign key to `users`) and joins `USER_TABLES`, the account delete and, unless it says why not, the export (`src/account_data.rs`); `tests/account_data.rs` fails until it does.
- **Queries** use `crate::query!`, `crate::query_as!` or `crate::query_scalar!` (`src/db.rs`), never `sqlx::query` with a string in `src/`. Each one is checked at compile time against the SQLite schema the migrations build (tables, columns, parameter count, and for `query_as!` each column against the struct's field), and runs through the `Any` pool. sqlx checks against one database only, so Postgres is covered by the tests: every repository test runs on both. Parameters are `$1`, `$2`, …; nullable or computed columns take sqlx's overrides (`AS "count!"`).
- **The query cache.** The check reads `.sqlx` (`SQLX_OFFLINE` is set in `.cargo/config.toml`), so building needs no database. A new or changed query fails to compile until `scripts/sqlx-prepare.sh` has regenerated the cache; CI runs it with `--check`.
- **Types**, enforced by `tests/portable_sql.rs`: `BIGINT` for integers, flags (0 or 1) and instants; `DOUBLE PRECISION` for decimals; `TEXT` for everything else (ids, local dates as `YYYY-MM-DD`, JSON). No `BOOLEAN` (the `Any` driver can't read it from SQLite), no `INTEGER` (32-bit on Postgres), no date or time types.
- **Instants** are `BIGINT` Unix milliseconds in UTC, in columns named `…_at`, with the time from the app (`db::now_ms()`), never the database's clock.

## Rules

- **Isolation.** Every row a user owns carries `user_id`. Every query on user data goes through the repository layer; no handler builds SQL. A repository function that reaches a user's data takes `&UserScope` (`src/scope.rs`), never a bare user id, and compares `user_id` with it in every query. A handler gets its scope only from `AuthUser` (`auth.scope`); `UserScope::system` is for jobs and tests. `tests/scoped_sql.rs` enforces all of this: a new repository module joins its `REPOSITORIES`, and a lookup that must find a user before anyone is signed in carries `// isolation: unscoped, <why>` just above its SQL. Every operation has a case in `cases()` of `tests/isolation.rs`: seed the two users' data (`TestUser::scope()` reaches the repositories directly) and assert neither sees nor changes the other's, the admin included; another user's data answers `404`. An operation that serves no user data says why there instead. An unscoped query blocks the merge.
- **Portable SQL.** Migrations live in `migrations/` and run on SQLite and Postgres. Use only the common subset: `ON CONFLICT`, not `INSERT OR REPLACE`; instants as `BIGINT` UTC milliseconds; no function, operator or type only one of them has. `tests/portable_sql.rs` lints migrations and the SQL in `src/`; a rule it misses is added there. Queries go through the checked macros ([Database](#database)).
- **Times.** Instants are stored in UTC. Each activity and health day keeps its local date and UTC offset, so a time-zone change never moves history.
- **The contract.** Handlers match `contracts/openapi.yaml`, and `tests/contract.rs` fails the build when they don't. Add a route in `routes` (`src/app.rs`) with its method and the contract's path template (`.get("/api/v1/activities/{id}", handler)`), never with `Router::route`. Add an exchange to `exchanges` in `tests/contract.rs` for each response the operation documents; each is checked for its status, headers, body and request body against the contract. A change to the API changes the contract in the same pull request and regenerates the Dart client. It stays backward compatible with released app versions unless the issue says otherwise.
- **Ported code.** A module ported from `apps/planner` passes its fixtures in `contracts/fixtures/<module>/`, with any float tolerance stated in the test. A change to a ported rule changes the Python, regenerates the fixtures and changes the Rust in one pull request.
- **Secrets.** Each user's Garmin and intervals.icu keys are encrypted with `PULSE_SECRET_KEY` (read from a file), returned only as their last 4 characters, and never logged. They go through `src/user_secrets.rs` only: `list` and `get` show the last 4 and decrypt nothing; `reveal` is for the job that calls the service, and its `Secret` (whose `Debug` hides it) never goes into a response, a log line or an error. The export leaves secrets out; the account delete removes them with the rest of the account. Changes to the encryption scheme (`src/secret_box.rs`) or to the account and token rules are human-only.
- **Logs.** JSON, with a request id. Never health values, keys, emails or cycle data, in logs or in error messages.
- **Jobs.** Jobs run per user on the shared scheduler (`src/jobs/`), with a per-user lock, and are staggered so users don't all sync at the same minute. A new job implements `Job` (a stable snake_case `kind`, how often it runs, and `run` for one user, with that user's `UserScope`) and joins `jobs::registered()`. It returns `Outcome::NothingToDo` when the user has nothing for it (no Garmin connected), and fails with a `JobError` code (`key_expired`), never an error's text: the code is stored and shown on the status endpoints. A run that needs to happen now (after connecting Garmin, after a sync) calls `jobs::repo::request_run`. A run holds the user's lock for at most `jobs::LEASE` and is cut off then.
- **Retried writes.** A write the app queues and retries (check-ins, routine taps) takes the `Idempotency-Key` header (`#/components/parameters/IdempotencyKey` in the contract): the handler reads it with `IdempotencyKey::from_headers`, refusing a malformed one with the other fields, and the repository calls `idempotency::claim` in the write's transaction with the method and path. A repeat is not applied again and answers with the data as it is now; a key reused with another request answers `422 idempotency_key_reused`.
- **Deleting an account** deletes every row and file of that user (`src/account_data.rs`): the rows of every table in `USER_TABLES`, the invites they created and the account in one transaction, and their folder `<files>/<user_id>` whole. The password is asked again. The admin can leave only as the last account, and the server then waits for a new first account. A new table joins `USER_TABLES`; a new kind of file goes under the user's folder, and joins the export.
- **Test data.** Tests seed invented users and data, never real health data.
