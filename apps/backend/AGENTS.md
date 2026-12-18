# apps/backend

Guide for `pulse-api`, the Rust backend. Read the root [AGENTS.md](../../AGENTS.md) first; its rules apply here too.

`pulse-api` is the only service the app talks to: axum on tokio, sqlx on SQLite (Postgres later). It owns every table and the accounts, devices and sessions. It runs the per-user sync jobs (the Garmin Personal API, sends to intervals.icu) and takes in phone health uploads, MacroFactor imports, routine taps and check-ins. It computes the scores (load, recovery, strain, sleep, fuel, muscle readiness, zones, workout metrics) and serves `/api/v1`. It calls `pulse-planner` (`apps/planner`) over the internal planner contract. See [architecture.md](../../docs/pulse/architecture.md).

The backend skeleton issue creates this crate. Until then this guide describes the target, and that issue makes the commands below real and updates them.

## Commands

Run from `apps/backend`:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                               # unit, repository and API tests; the database tests on SQLite and on Postgres
```

All of them must pass before you push. If this machine can't run the Postgres tests (no Docker, for example), say so in the pull request; CI runs them.

## Rules

- **Isolation.** Every row a user owns carries `user_id`. Every query on user data goes through the repository layer, which takes the authenticated user; no handler builds SQL. Every endpoint has a case in the two-user isolation tests: seed two users and assert neither sees the other's data. An unscoped query blocks the merge.
- **Portable SQL.** Migrations live in `migrations/` and run on SQLite and Postgres. Use only the common subset: `ON CONFLICT`, not `INSERT OR REPLACE`; instants in UTC through one timestamp type; no SQLite-only functions. Queries are sqlx's compile-time checked ones.
- **Times.** Instants are stored in UTC. Each activity and health day keeps its local date and UTC offset, so a time-zone change never moves history.
- **The contract.** Handlers match `contracts/openapi.yaml`. A change to the API changes the contract in the same pull request and regenerates the Dart client. It stays backward compatible with released app versions unless the issue says otherwise.
- **Ported code.** A module ported from `apps/planner` passes its fixtures in `contracts/fixtures/<module>/`, with any float tolerance stated in the test. A change to a ported rule changes the Python, regenerates the fixtures and changes the Rust in one pull request.
- **Secrets.** Each user's Garmin and intervals.icu keys are encrypted with `PULSE_SECRET_KEY` (read from a file), returned only as their last 4 characters, and never logged. Changes to the encryption scheme or to the account and token rules are human-only.
- **Logs.** JSON, with a request id. Never health values, keys, emails or cycle data, in logs or in error messages.
- **Jobs.** Jobs run per user on the shared scheduler, with a per-user lock, and are staggered so users don't all sync at the same minute.
- **Deleting an account** deletes every row and file of that user. A new table or file folder joins the delete and the export.
- **Test data.** Tests seed invented users and data, never real health data.
