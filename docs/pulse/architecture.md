# Architecture

## Components

```
 Flutter app (Android, iOS)
   │  HTTPS /api/v1 (OpenAPI contract)            reads Health Connect / HealthKit on the phone
   ▼
 Caddy (TLS)  ── on the Tailscale network only
   ▼
 pulse-api  (Rust: axum, tokio, sqlx)
   ├─ accounts, devices, sessions
   ├─ sync jobs: Garmin Personal API per user, intervals.icu sends
   ├─ ingest: phone health uploads, MacroFactor imports, routine taps, check-ins
   ├─ engine: load (TSS), recovery, strain, sleep, fuel, muscle readiness, zones, workout metrics
   ├─ push: notification queue and delivery
   └─ planner client ──HTTP/JSON (internal)──▶ pulse-planner (Python, tri-planner's planner, stateless)
   ▼
 SQLite (Postgres later)
```

| Path | What | Language |
| --- | --- | --- |
| `apps/backend` | `pulse-api`, the only service the app talks to; owns every table | Rust |
| `apps/mobile` | The Flutter app | Dart |
| `apps/planner` | tri-planner's planning code (`plan`, `races`, `scheduler`, `planner`, `adaptation`, `workouts`, `watch_workouts`), run headless behind an internal JSON API | Python |
| `contracts/openapi.yaml` | The `/api/v1` contract; the Dart client is generated from it, the Rust handlers are checked against it | OpenAPI 3.1 |
| `contracts/planner.yaml` | The internal planner contract | OpenAPI 3.1 |
| `contracts/fixtures/` | Golden inputs and outputs shared by Python and Rust while code is ported | JSON |
| `design/` | Pulse tokens exported for Flutter (`tokens.json` → generated `ThemeData`), design cards (screens) | |
| `deploy/` | Compose file, Caddyfile example, backup scripts | |

## Rust first, ported gradually

From the first milestone, `pulse-api` owns the data, the syncs, the scores and the API. tri-planner's Python stops storing anything: it becomes `pulse-planner`, a stateless service that `pulse-api` calls with everything a solve needs.

Port order, each step done only when the Rust version matches the Python one on the golden fixtures:

1. **Formulas with no state:** zones (`zones.py`), activity TSS and FIT summaries (`load.py`), workout metrics (NP, IF, TSS, decoupling), readiness baselines and assessment (`readiness.py`), nutrition targets (`nutrition.py`). These are needed in Rust for v1 anyway.
2. **Workout library:** `workouts.py`, `watch_workouts.py`, `fit_workout.py`, and sending to intervals.icu (`send_workouts.py`). The library, the watch workouts and the send are ported (`apps/backend/src/workout_library.rs`, `watch_workouts.rs`, `send_workouts.rs`); `fit_workout.py` isn't yet.
3. **Plan building:** `plan.py`, `races.py`, `adaptation.py`, then the v2 plan types (plans.md).
4. **The weekly scheduler last:** `scheduler.py`, `planner.py`, `draft.py`, `decisions.py`. The CP-SAT model moves to Rust only after a spike shows the `cp_sat` crate (Rust bindings to OR-Tools CP-SAT) solves a real week with the same result, and `tests/rules.py` is ported as the acceptance check. If the bindings fall short, the scheduler stays in Python behind the planner contract, indefinitely. The spike ([spikes/cp-sat-week](../../spikes/cp-sat-week/README.md)) found they don't: on the Python scheduler's own models for invented weeks, the crate returns the same status, objective and assignment. A port still needs its own model builder (the crate's has no intervals, no-overlap or cumulative) and OR-Tools in the backend's images and CI.

Parity: for each ported module, `contracts/fixtures/<module>/` holds inputs and the Python outputs; a Rust test asserts equality (with stated tolerances for floats). Python is deleted only after the Rust version has run in production for two weeks without a fixture difference.

tri-planner's web pages (FastAPI templates) are retired in the fork: they assume one user and their own SQLite. A desktop planning view, if wanted later, is a Flutter web build of the same app.

## Multi-user

- **Accounts:** email + password (Argon2id), 8 to 256 characters. Sign-up is by invite: the first account created on an empty server is the admin; the admin creates invite codes, which last 7 days by default (the admin can choose 1 to 30). Optional OIDC later.
- **Devices and sessions:** sign-in on the phone returns a short-lived access token (15 min) and a refresh token per device, stored in the Keychain / Keystore. Refresh tokens rotate on use; a reused one revokes the device. A refresh token lasts 60 days, and each rotation starts a new 60 days, so a phone used at least every two months stays signed in. The account page lists devices and can revoke them. Changing the password signs out every other device (their refresh tokens are revoked); the device that changed it stays signed in.
- **Sign-in limits:** sign-up, sign-in and refresh share a limit per client address: 20 attempts at once, then 10 a minute. Per account, 10 wrong passwords within 15 minutes lock that email's sign-in for 15 minutes; devices already signed in keep refreshing, and an email with no account locks the same way so the answer never reveals which emails exist. A refused attempt gets `429 too_many_attempts` with `Retry-After`. Each value is a server setting (`PULSE_AUTH_*`, apps/backend/AGENTS.md); these are the defaults. Behind a reverse proxy, the client is the right-most `X-Forwarded-For` address that isn't in `PULSE_TRUSTED_PROXIES`.
- **Isolation:** every row a user owns carries `user_id`; every query in `pulse-api` goes through a repository layer that takes the authenticated user, so no handler builds unscoped SQL. Tests seed two users and assert one never sees the other's data, endpoint by endpoint.
- **Secrets per user:** each user's Garmin Personal API key and intervals.icu key are encrypted with the server key, shown only by their last 4 characters, never logged or returned.
  - **Server key:** 32 random bytes as base64 (`openssl rand -base64 32`), either in a file that `PULSE_SECRET_KEY_FILE` names (recommended) or in the variable `PULSE_SECRET_KEY` itself. Setting both stops the server from starting, so there is never a doubt about which key is in use. A malformed file or value stops the server from starting. The server removes `PULSE_SECRET_KEY` from its environment once read, and never logs the key or any part of it. A missing file lets it start, but anything that needs a secret (connecting Garmin or intervals.icu) answers that the server key isn't configured. The key file is kept out of the backups and backed up separately.
  - **Cipher:** XChaCha20-Poly1305 with a random 24-byte nonce per encryption. The user id and the secret's kind are bound as associated data, so a ciphertext can't be moved to another user or another kind of secret.
  - **Stored format:** one text column `v1:<key id>:<base64 of nonce and ciphertext>`, so key rotation can be added later without a migration. Rotation (an old and a new key and a re-encrypt command) is out of scope for v1.
  - **Last 4:** stored in plain text in its own column, so listing a user's connections never decrypts anything.
- **Jobs per user:** the Garmin sync, score refresh, sends and notifications run per user on a shared scheduler with a per-user lock, staggered so many users don't sync at the same minute. Each user sees when their jobs last ran and run next (`GET /api/v1/jobs`), and the admin sees job health across users (`GET /api/v1/admin/jobs`): times, statuses and error codes, never health data.
- **Deleting an account** deletes every row and file of that user, and the export (JSON + FIT files) is available before.
- **Admin** sees users, last sync and job health, never anyone's health data.

## Storage

- sqlx with compile-time checked queries and migrations in `apps/backend/migrations`. One code path for both databases (sqlx's `Any` pool); queries are checked at compile time against the SQLite schema, and Postgres is covered by running every migration and repository test on it too.
- **Postgres-ready rule:** SQL only in the common subset (no `INSERT OR REPLACE`, use `ON CONFLICT`; instants as `BIGINT` Unix milliseconds in UTC, the one timestamp type; no SQLite-only functions). A lint (`apps/backend/tests/portable_sql.rs`) enforces it. CI runs the migration and repository tests on both SQLite and Postgres from the first milestone, so switching is a configuration change.
- Times: instants in UTC; each activity and health day keeps its local date and UTC offset (as tri-planner does), so a time-zone change never moves history.
- Raw files (FIT, imports) on disk under a per-user folder, referenced from the database; included in backups.

## The planner contract (internal)

`pulse-api` → `pulse-planner`, JSON over HTTP on localhost or the compose network, never exposed.

- `POST /solve-week`: settings (windows, facilities, other activities, strength routines with their muscles), the active plans (plans.md) and their phase for the week, recent load and readiness per day, done activities, week edits and pins, forecast. Returns sessions with day, time, place, workout version, targets, and the explanation (drops, trade-offs, decisions to ask).
- `POST /build-plan`: a plan's goal and inputs → its phases and weekly targets, and the goal time's realism check.
- `POST /adapt`: signals (missed key sessions, red days, ramp, under-fuelling) → week changes with their reasons.
- Stateless and deterministic (fixed solver seed and worker count), so the same request gives the same answer and fixtures can capture it.

`pulse-api`'s planner client (`apps/backend/src/planner.rs`) builds each request from the user's data: the time zone, units and thresholds Pulse holds written over the user's planning settings, readiness per day, the week's done activities and the recent load. Each user's plans (`plans`, with their priorities, goals and built weeks) and planning settings (`planning_settings`) are stored by `pulse-api` too (plans.md, "The plan model"); the `week_solve` job builds and solves the weeks ahead from them (plans.md, "When the weeks are solved"). It stores each user's solved weeks (`solved_weeks`, one per user and week) with their explanation and what they were solved with, sends a week's last placements back as `previous` and the week before's Sunday as `day_before`, and carries them in the account export. `/readyz` calls the planner's `/healthz`.

## The app

- Flutter, one codebase, iOS and Android from day one. State with Riverpod; navigation with go_router; API client generated from `contracts/openapi.yaml`.
- The `health` package (or platform channels where it falls short) reads Health Connect and HealthKit; a background task uploads new samples (WorkManager on Android, BGTaskScheduler on iOS, plus on every app open).
- Theme generated from the Pulse design system's `tokens.json`: dark first, light supported; motion tokens as `Duration`/`Curve` constants; reduced motion respected.
- Offline: the app caches the last fetched day and shows it with its timestamp; writes (check-ins, routine taps) queue and retry, each attempt with the write's `Idempotency-Key`, so the server applies a retried write once. No offline score computation in v1.

## Deployment

- One compose stack: `pulse-api`, `pulse-planner`, the database volume. Caddy and Tailscale are the operator's, in front.
- Images built in CI for amd64 and arm64.
- Health checks: `/healthz` (process), `/readyz` (database, planner reachable).
- Logs as JSON with a request id; no health values, keys or emails in logs.
- Backups: nightly SQLite backup (`VACUUM INTO`) plus the files folder; a restore drill documented.
