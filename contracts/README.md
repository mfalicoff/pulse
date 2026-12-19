# contracts

The contracts between Pulse's parts, and the fixtures that keep a Rust port equal to the Python it replaces. They come
before the code: the app's client is generated from them, the backend is checked against them, and every port is
checked against the fixtures. See [architecture.md](../docs/pulse/architecture.md#components).

| Path | What | Used by |
| --- | --- | --- |
| [`openapi.yaml`](openapi.yaml) | `/api/v1`, the API the app talks to (OpenAPI 3.1) | `apps/backend` (handlers checked against it), `apps/mobile` (the Dart client is generated from it) |
| [`planner.yaml`](planner.yaml) | The internal planner contract, `pulse-api` → `pulse-planner` (OpenAPI 3.1) | `apps/backend` (the planner client), `apps/planner` (the headless API) |
| [`fixtures/`](fixtures/README.md) | Golden inputs and the Python's outputs, per ported module | `apps/planner` (generates them), `apps/backend` (its tests reproduce them) |

`planner.yaml` is complete for its three endpoints (the headless planner API, `apps/planner`'s `planner_api.py`).
`openapi.yaml` is a skeleton for now: the shared parts and the endpoints' envelopes. The issue that builds a feature
adds its paths and schemas.

## Conventions

These hold in both contracts, and in the fixtures.

- **JSON names** are `snake_case`. Enum values are lower-case `snake_case`, except names kept from tri-planner
  (`Phase`: `Base`, `Build`).
- **Instants** are UTC, RFC 3339 with a `Z` (`2026-03-02T06:15:00Z`). **Local dates** are `YYYY-MM-DD` and **local
  clock times** `HH:MM`. Anything tied to the user's day (an activity, a health day) carries its local date and its
  UTC offset in minutes (`utc_offset_min`), so a time-zone change never moves history.
- **Durations** are whole minutes (`minutes`), unless a field's name says otherwise (`seconds`, `_s`).
- **Weekdays** are 0 (Monday) to 6 (Sunday).
- **Units** are metric in the API (metres, kilograms, °C); the app converts for display.
- **Ids** are strings. Clients never parse them.
- **Errors** in `/api/v1` are `Error` (`code`, `message`, `request_id`, optional `fields`). The app branches on
  `code`; `message` never holds health values, keys or emails. Another user's data answers `404`, never `403`.
- **Authentication:** every `/api/v1` path needs the bearer access token unless it says `security: []`.
- **Retried writes** take the `Idempotency-Key` header (`#/components/parameters/IdempotencyKey`): the app sends
  the same key with every attempt at one write, and a repeat of a key already applied for the user is not applied
  again. A write the app's queue sends adds the parameter to its operation.
- **Open objects** (`additionalProperties: true`) mark a part a later issue defines. A field, once added, keeps its
  name and meaning.

## Changing a contract

- A change to `/api/v1` changes `openapi.yaml` first, then the handlers and the generated Dart client, in the same
  pull request. It stays backward compatible with released app versions unless the issue says otherwise: add optional
  fields and new paths; don't rename, remove or tighten.
- A change to the planner contract changes `planner.yaml`, the planner's API and the backend's planner client
  together, and regenerates the `planner` fixtures.
- Bump `info.version` (semver) with every change: minor for additions, major for a break.

## Checks

```bash
uv run --script scripts/check_contracts.py   # from the repository root
```

It validates both files as OpenAPI 3.1 and the layout of `fixtures/` ([fixtures/README.md](fixtures/README.md)). CI runs
it on every pull request (`tests.yml`, "Contracts").

The backend's `tests/contract.rs` checks `pulse-api` against `openapi.yaml`: the router serves exactly the contract's
operations, and every documented response is served and matches its schema, headers and request body. It runs with
`cargo test` in `apps/backend` (`tests.yml`, "Backend").
