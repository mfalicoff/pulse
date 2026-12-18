# Work breakdown

The issues to create in Linear for the agent pipeline (../development/agents/README.md). Each line is one issue: an id used here for dependencies, a title, its Platform labels and what blocks it. Sizes aim at one pull request each. Design-card issues (label `design`) must merge before the screen issues they block.

Platform labels: `backend` (Rust, `apps/backend`), `mobile` (Flutter and Android, runs on Linux), `ios` (needs Xcode, the iOS simulators or signing: the Mac, used as a last resort, so keep these issues small), `planner` (Python, `apps/planner`), `design` (design cards), `infra` (CI, deployment, docs, pipeline).

## M0 Repository foundation

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M0-1 | Move tri-planner's Python into `apps/planner`, keep its tests green, retire its web pages and their tests | planner, infra | |
| M0-2 | Root `AGENTS.md` and per-app guides for the new layout; `docs/pulse/` committed | infra | M0-1 |
| M0-3 | Adapt the agent pipeline (orchestrator, dev worker, reviewer, review workflow) for Pulse's platforms | infra | M0-2 |
| M0-4 | `contracts/`: OpenAPI skeleton for `/api/v1`, planner contract skeleton, fixtures folder and its README | backend, infra | M0-2 |
| M0-5 | Export the Pulse design system to `design/` (tokens.json, icons), generated from `design/source` by `scripts/design_tokens.py` | design | M0-2 |
| M0-6 | Turn the designed canvas screens into design cards with renders and a parity check | design | M0-5 |

## M1 Backend foundation (Rust)

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M1-1 | `pulse-api` skeleton: axum, config from env and files, JSON logs with request ids, `/healthz` and `/readyz` | backend | M0-4 |
| M1-2 | Database: sqlx, migrations, CI on SQLite and Postgres, the Postgres-ready SQL rule as a lint | backend, infra | M1-1 |
| M1-3 | Accounts: first-user admin, invite codes, Argon2id passwords, sign-in, access and rotating refresh tokens per device, revoke | backend | M1-2 |
| M1-4 | User-scoped repository layer and the two-user isolation test harness | backend | M1-3 |
| M1-5 | Per-user secrets encrypted with the server key (last-4 display, never logged) | backend | M1-4 |
| M1-6 | Job scheduler: per-user jobs, locks, staggering, status endpoint | backend | M1-4 |
| M1-7 | OpenAPI check: handlers against `contracts/openapi.yaml` in CI | backend, infra | M1-1 |
| M1-8 | Compose deployment (api, planner, volume), Caddy example, backups and restore drill docs | infra | M1-2 |
| M1-9 | Account export (JSON + files) and delete account | backend | M1-4 |

## M2 Data ingest

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M2-1 | Garmin Personal API client in Rust (token exchange, activities, FIT download, daily metrics) | backend | M1-5 |
| M2-2 | Garmin sync job per user (first sync 8 weeks, overlap, expiry warning) | backend | M2-1, M1-6 |
| M2-3 | FIT parsing: streams, laps, sessions, running dynamics, power (`fitparser`) | backend | M1-2 |
| M2-4 | `POST /health/samples`: idempotent batched upload of nutrition, weight, workouts, cycle, steps, sleep | backend | M1-4 |
| M2-5 | Activity merging across Garmin and Health Connect / HealthKit (one activity per session) | backend | M2-2, M2-4 |
| M2-6 | Routines: CRUD, exercise catalogue with muscle weights, mapping unknown exercises | backend | M1-4 |
| M2-7 | Linking a strength session to a routine (title match, then ask), template sets | backend | M2-5, M2-6 |
| M2-8 | MacroFactor export and Workout Log import ported from `macrofactor.py` | backend | M2-6 |
| M2-9 | Check-ins API | backend | M1-4 |

## M3 Engine, ported with parity fixtures

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M3-1 | Fixture generator in `apps/planner` for zones, load, readiness and nutrition | planner | M0-4 |
| M3-2 | Zones in Rust (all methods, per sport, versioned by date) and the zones API | backend | M3-1 |
| M3-3 | Activity TSS and daily fitness, fatigue, form in Rust | backend | M3-1, M2-3 |
| M3-4 | Readiness baselines and verdict in Rust; Recovery 0–100 on top | backend | M3-1, M2-2 |
| M3-5 | Strain (live) and the strain target | backend | M3-3, M3-4 |
| M3-6 | Sleep score and sleep need | backend | M2-2 |
| M3-7 | Nutrition targets ported; Fuel score | backend | M3-1, M2-4 |
| M3-8 | Muscle fatigue model (sets, template sets, cardio) and muscle readiness | backend | M2-7, M3-3 |
| M3-9 | Workout metrics: NP, IF, TSS, VI, EF, decoupling, curves, time in zone, splits, recovery HR | backend | M2-3, M3-2 |
| M3-10 | Menstrual cycle: phase estimate, phase baselines, context text | backend | M3-4, M2-4 |
| M3-11 | Day and score endpoints for Today, Recovery, Strain, Sleep, Train | backend | M3-4, M3-5, M3-6, M3-8 |

## M4 App foundation (Flutter)

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M4-1 | Flutter project, Riverpod, go_router, theme generated from `design/tokens.json`, motion constants, reduced motion | mobile | M0-5 |
| M4-2 | Generated API client and auth (server address, sign-in, token storage, refresh) | mobile | M4-1, M1-3, M1-7 |
| M4-3 | Health Connect reading and background upload on Android | mobile | M4-2, M2-4 |
| M4-4 | HealthKit reading, entitlement and background upload on iOS | ios | M4-2, M2-4 |
| M4-5 | CI: Android build and tests on Linux; iOS build and tests on the Mac | infra, ios | M4-1 |
| M4-6 | Golden-image tests against the design cards | mobile, design | M4-1, M0-6 |

## M5 v1 screens

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M5-0 | Design cards: sign in, strength workout detail, walk/hike and other workout details, routines, settings pages, admin | design | M0-6 |
| M5-1 | Welcome, sign in and create account from invite | mobile | M4-2, M5-0 |
| M5-2 | Connect data (Garmin key, permissions, calibration) | mobile | M4-3, M2-2 |
| M5-3 | Today | mobile | M3-11 |
| M5-4 | Recovery, Strain and Sleep details | mobile | M3-11 |
| M5-5 | Workout details: run with GPS map, ride with power | mobile | M3-9 |
| M5-6 | Workout details: strength, walk/hike, other | mobile | M3-9, M5-0 |
| M5-7 | Train and Log a routine | mobile | M3-8, M2-7 |
| M5-8 | Routines editor | mobile | M2-6, M5-0 |
| M5-9 | Morning check-in (with cycle fields) and the insight sheet | mobile | M2-9, M3-10 |
| M5-10 | Training zones | mobile | M3-2 |
| M5-11 | Settings, devices, export, delete account, admin | mobile | M1-9, M5-0 |
| M5-12 | iOS pass over every v1 screen on the simulators | ios | M5-1 … M5-11 |

## M6 Notifications (local only, notifications.md)

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M6-1 | Notification table, per-type settings, quiet hours, inbox API; the app fetches pending server notifications after each background upload | backend, mobile | M1-6 |
| M6-2 | Local "which routine?" notification from the phone's upload, with actions | mobile | M4-3, M2-7 |
| M6-3 | iOS local notification and actions | ios | M4-4, M6-2 |

## M7 Planner service

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| M7-1 | Headless planner API (`/solve-week`, `/build-plan`, `/adapt`), stateless and deterministic | planner | M0-1, M0-4 |
| M7-2 | `pulse-api` planner client and storing solved weeks per user | backend | M7-1, M1-4 |
| M7-3 | Sending workouts to the watch through intervals.icu, ported to Rust | backend | M7-2 |
| M7-4 | Spike: solve a real week with the Rust `cp_sat` bindings and compare with Python | backend | M7-1 |

## v2

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| V2-1 | Design cards: plans home, catalogue, setup, week, planned session, plan detail, conflict sheet; Today and Train with a plan | design | M0-6 |
| V2-2 | Plan model: several plans per user, priorities, goal types | backend, planner | M7-2 |
| V2-3 | One weekly solve over every active plan: shared load budget, hard days across sports, shared legs, aligned phases | planner | V2-2 |
| V2-4 | Running plan catalogue (start running, 5K/10K, PB, half, marathon, base, return) | planner | V2-3 |
| V2-5 | Cycling plan catalogue (FTP builder, endurance base, gran fondo, climbing) | planner | V2-3 |
| V2-6 | Triathlon plans on the new plan model | planner | V2-3 |
| V2-7 | Plans screens | mobile | V2-1, V2-2 |
| V2-8 | Fuel and Trends screens | mobile | M3-7, M3-3 |

## v3

| Id | Issue | Labels | Blocked by |
| --- | --- | --- | --- |
| V3-1 | Design cards: correlations, insight history, notification inbox | design | |
| V3-2 | Learned correlations (8+ paired observations, consistent direction) | backend | M3-11 |
| V3-3 | Insight rules engine with feedback | backend | V3-2 |
| V3-4 | Insights screens | mobile | V3-1, V3-3 |
