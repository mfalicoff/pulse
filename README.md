# Pulse

A self-hosted health and training app for Android and iOS, for several people on one server. Pulse reads a Garmin
watch, MacroFactor (food and workouts) and the phone's health store (Health Connect on Android, HealthKit on iOS),
turns them into daily scores (recovery, strain, sleep, fuel, muscle readiness, fitness) and explains them. From v2 it
also runs training plans.

Every data source is optional: with none of them, Pulse still works from check-ins and routine taps, and each score
says what it is missing.

Pulse is a fork of [tri-planner](https://github.com/mfalicoff/tri-planner). It keeps tri-planner's training science
and planner, and adds a Rust backend and a Flutter app. The Python is ported to Rust one piece at a time.

## What's here

| Path | What |
| --- | --- |
| [apps/backend](apps/backend/AGENTS.md) | `pulse-api` (Rust), the only service the app talks to: accounts, syncs, scores and `/api/v1` |
| [apps/mobile](apps/mobile/AGENTS.md) | The Flutter app, Android and iOS from one codebase |
| [apps/planner](apps/planner/AGENTS.md) | tri-planner's planning code (Python, OR-Tools CP-SAT), run headless as `pulse-planner` until it is ported |
| [contracts](contracts/README.md) | The `/api/v1` contract, the internal planner contract and the fixtures a Rust port must reproduce |
| [design](design/README.md) | The Pulse design system for Flutter and the design cards each screen must match |
| [deploy](deploy/README.md) | The Compose stack, a Caddyfile example and the backups |
| [docs/pulse](docs/pulse/README.md) | The design docs and the decision log |

The science behind the plan and the nutrition targets is in [docs/training-science.md](docs/training-science.md), and
the scores are defined in [docs/pulse/scoring.md](docs/pulse/scoring.md).

## Run your own

[deploy/README.md](deploy/README.md) covers installing the stack on a home server behind Caddy and Tailscale,
upgrading, and the backups and restores.

## Develop

`nix develop` gives a shell with everything the apps need: Rust (cargo, clippy, rustfmt) for `apps/backend`,
Flutter, JDK 17 and the Android SDK (with the emulator on Linux) for `apps/mobile`, and Python 3.12 and uv for
`apps/planner` and `scripts/`. With `direnv`, `.envrc` loads it on entry. Gradle won't build Flutter's own plugins
from the read-only Nix store, so the shell points `FLUTTER_ROOT` at a writable copy of the SDK that it makes once
under `~/.cache/pulse/flutter-sdk` (or `$XDG_CACHE_HOME`); `flutter build apk` works from it. Without Nix, install those tools yourself;
each app's guide lists the versions it needs.

[AGENTS.md](AGENTS.md) maps the repository, and each app's guide has its commands. In short:

```bash
cd apps/backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cd apps/mobile && dart format --set-exit-if-changed . && flutter analyze && flutter test
cd apps/planner && uv sync && uv run pytest -n auto && uv run ruff check . && uv run ruff format --check .
```
