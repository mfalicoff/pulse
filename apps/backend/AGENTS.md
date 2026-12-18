# apps/backend

Guide for `pulse-api`, the Rust backend. Read the root [AGENTS.md](../../AGENTS.md) first; its rules apply here too.

`pulse-api` is the only service the app talks to: axum on tokio, sqlx on SQLite (Postgres later). It owns every table and the accounts, devices and sessions. It runs the per-user sync jobs (the Garmin Personal API, sends to intervals.icu) and takes in phone health uploads, MacroFactor imports, routine taps and check-ins. It computes the scores (load, recovery, strain, sleep, fuel, muscle readiness, zones, workout metrics) and serves `/api/v1`. It calls `pulse-planner` (`apps/planner`) over the internal planner contract. See [architecture.md](../../docs/pulse/architecture.md).

## Commands

Run from `apps/backend`:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                               # unit, repository and API tests; the database tests on SQLite and on Postgres
```

All of them must pass before you push. If this machine can't run the Postgres tests (no Docker, for example), say so in the pull request; CI runs them (`tests.yml`, "Backend").

Run the server locally with `PULSE_PLANNER_URL=http://localhost:8000 cargo run` (the planner's address outside compose). It listens on `0.0.0.0:8080` and creates `pulse.db` in the working directory unless configured otherwise.

## Layout

| Path | What |
| --- | --- |
| `src/main.rs` | Start-up: configuration, logger, listener, graceful shutdown on Ctrl-C and SIGTERM |
| `src/config.rs` | `Config`, read once from environment variables and files |
| `src/app.rs` | `AppState` (database pool, HTTP client), `routes` (every operation, recorded as it is added) and `router`: the routes, the fallbacks and the middleware |
| `src/request_id.rs` | The request id middleware: one `request` span per request and a `request finished` line |
| `src/logging.rs` | The JSON logger |
| `src/error.rs` | `ApiError`, the `Error` body of `contracts/openapi.yaml` |
| `src/health.rs` | `/healthz` and `/readyz` |
| `tests/api.rs` | HTTP tests through the router (no listener) |
| `tests/contract.rs` | The handlers against `contracts/openapi.yaml`: the same operations, and one exchange per documented response, each checked against its schema |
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

A new setting goes in `Config`, this table and its tests.

## Requests, logs and errors

- **Request id.** Every response carries `X-Request-Id`. A client's id is kept when it is at most 64 letters, digits, `-` or `_`; anything else is replaced by a new UUID.
- **Logs** are JSON, one object per line on standard output. Each line inside a request carries `span.request_id`, `span.method` and `span.route`, the route template (`/api/v1/activities/{id}`), never the path or the query. Every request ends with one `request finished` line with `status` and `latency_ms`; `/healthz` and `/readyz` log it at `debug` unless they fail. Log fields name what ran and whether it worked; never put a value from a request, a database row or an error's text in a log line.
- **Errors** are `ApiError`, which renders the contract's `Error` body with the request id: `ApiError::new(status, code, message, &request_id)` with the `RequestId` from the request's extensions. Unknown paths answer `404 not_found` and wrong methods `405 method_not_allowed` in the same body.
- **Health checks.** `/healthz` answers as long as the process serves requests. `/readyz` runs `SELECT 1` on the database and calls the planner's `/healthz`, concurrently, each within `PULSE_READY_TIMEOUT_MS`, and answers `503` naming the failing dependency. Neither needs authentication.

## Rules

- **Isolation.** Every row a user owns carries `user_id`. Every query on user data goes through the repository layer, which takes the authenticated user; no handler builds SQL. Every endpoint has a case in the two-user isolation tests: seed two users and assert neither sees the other's data. An unscoped query blocks the merge.
- **Portable SQL.** Migrations live in `migrations/` and run on SQLite and Postgres. Use only the common subset: `ON CONFLICT`, not `INSERT OR REPLACE`; instants in UTC through one timestamp type; no SQLite-only functions. Queries are sqlx's compile-time checked ones.
- **Times.** Instants are stored in UTC. Each activity and health day keeps its local date and UTC offset, so a time-zone change never moves history.
- **The contract.** Handlers match `contracts/openapi.yaml`, and `tests/contract.rs` fails the build when they don't. Add a route in `routes` (`src/app.rs`) with its method and the contract's path template (`.get("/api/v1/activities/{id}", handler)`), never with `Router::route`. Add an exchange to `exchanges` in `tests/contract.rs` for each response the operation documents; each is checked for its status, headers, body and request body against the contract. A change to the API changes the contract in the same pull request and regenerates the Dart client. It stays backward compatible with released app versions unless the issue says otherwise.
- **Ported code.** A module ported from `apps/planner` passes its fixtures in `contracts/fixtures/<module>/`, with any float tolerance stated in the test. A change to a ported rule changes the Python, regenerates the fixtures and changes the Rust in one pull request.
- **Secrets.** Each user's Garmin and intervals.icu keys are encrypted with `PULSE_SECRET_KEY` (read from a file), returned only as their last 4 characters, and never logged. Changes to the encryption scheme or to the account and token rules are human-only.
- **Logs.** JSON, with a request id. Never health values, keys, emails or cycle data, in logs or in error messages.
- **Jobs.** Jobs run per user on the shared scheduler, with a per-user lock, and are staggered so users don't all sync at the same minute.
- **Deleting an account** deletes every row and file of that user. A new table or file folder joins the delete and the export.
- **Test data.** Tests seed invented users and data, never real health data.
