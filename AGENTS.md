Pulse is a self-hosted health and training app for Android and iOS, used by several people on one server. It reads a Garmin watch, MacroFactor (food and workouts) and the phone's health store (Health Connect on Android, HealthKit on iOS). It turns them into daily scores (recovery, strain, sleep, fuel, muscle readiness, fitness) and explains them. From v2 it also runs training plans. The repository is a fork of tri-planner: it keeps tri-planner's training science and planner, and adds a Rust backend and a Flutter app. The Python is ported to Rust one piece at a time.

Start with [docs/pulse/README.md](docs/pulse/README.md): the design docs and the decision log. [architecture.md](docs/pulse/architecture.md) covers the components, the port, accounts, storage and the planner contract. [product-scope.md](docs/pulse/product-scope.md) lists the screens and which ones still need a design.

## Layout

Each app has its own guide (`AGENTS.md` in its folder) with its commands and rules. Read the root guide, then the guide of every app your change touches.

| Path | What | Platform label | Guide |
| --- | --- | --- | --- |
| `apps/backend` | `pulse-api` (Rust: axum, tokio, sqlx), the only service the app talks to. It owns every table, the syncs, the scores and `/api/v1` | `backend` | [apps/backend/AGENTS.md](apps/backend/AGENTS.md) |
| `apps/mobile` | The Flutter app, Android and iOS from one codebase | `mobile` (Linux, Android), `ios` (the Mac) | [apps/mobile/AGENTS.md](apps/mobile/AGENTS.md) |
| `apps/planner` | tri-planner's planning code (Python, OR-Tools CP-SAT), run headless as `pulse-planner` behind the internal planner contract until it is ported | `planner` | [apps/planner/AGENTS.md](apps/planner/AGENTS.md) |
| `contracts/` | `openapi.yaml` (the `/api/v1` contract), `planner.yaml` (the internal planner contract) and `fixtures/` (inputs and Python outputs that a Rust port must reproduce) | `backend`, `planner` | [contracts/README.md](contracts/README.md), [fixtures](contracts/fixtures/README.md) |
| `design/` | The Pulse design system exported for Flutter (`tokens.json`, icons) and the design cards in `design/cards`, one per screen (from the canvas, or drafted by an agent in `design/drafts`), the target each screen must match ([visual acceptance](design/visual-acceptance.md)) | `design` | its README |
| `deploy/` | The compose file (`pulse-api`, `pulse-planner`, the nightly backup, the data volume), a Caddyfile example, the backup and restore scripts and the automated restore drill | `infra` | [deploy/README.md](deploy/README.md) |
| `spikes/` | Throwaway spikes, each with a README of its findings. Not production code: nothing in `apps/` depends on them and CI doesn't build them | | |
| `docs/pulse/` | Pulse's design docs | | |
| `docs/development/agents/` | The agent pipeline: [README](docs/development/agents/README.md), [dev worker](docs/development/agents/dev-worker.md), [reviewer](docs/development/agents/reviewer.md), [orchestrator](docs/development/agents/orchestrator.md) | | |
| `docs/training-science.md` | The science behind the plan, the scheduler's rules and the nutrition targets, with sources and evidence levels. The scores are defined in [docs/pulse/scoring.md](docs/pulse/scoring.md) | | |
| `.github/workflows/` | CI: `tests.yml` (the planner's lint, format check and tests, the backend's `cargo fmt`, `clippy` and tests, the mobile app's `dart format`, `flutter analyze` and tests, its Android debug build, and on a macOS runner the `pulse_health` plugin's Swift tests (`swift test`, and `xcodebuild test` on an iPhone simulator), its iOS build without signing, its tests (the design-card goldens for `ios` among them, their captures uploaded) and its integration tests on an iPhone simulator, the contracts check, `scripts/check_contracts.py`, the design tokens check, `scripts/design_tokens.py --check`, and the design cards check, `scripts/design_cards.py check`), `images.yml` (the `pulse-api` and `pulse-planner` images built for amd64 and arm64, and the restore drill `deploy/drill.sh`), `pr-title.yml` (Conventional Commit titles, checked by `scripts/pr_title.py`) and `claude-review.yml` (the review) | `infra` | |

The milestones in [work-breakdown.md](docs/pulse/work-breakdown.md) create the folders that don't exist yet. Until then, a folder's guide describes the target. The issue that creates an app makes its commands real and updates its guide.

`nix develop` (the root `flake.nix`) gives a shell with every app's tools: Rust, Flutter with JDK 17 and the Android SDK, Python 3.12 and uv.

## Platforms

| Label | What | Where it runs |
| --- | --- | --- |
| `backend` | Rust, `apps/backend`, migrations, the API contract | Linux (fear) |
| `mobile` | Flutter shared code and Android, `apps/mobile` | Linux (fear), Android emulators included |
| `ios` | Anything that needs Xcode, the iOS simulators, HealthKit, iOS entitlements or signing | the Mac (fearful), last resort |
| `planner` | Python, `apps/planner`, and the fixtures generated from it | Linux (fear) |
| `design` | Design cards and tokens in `design/` | Linux (fear) |
| `infra` | CI, deployment, docs | Linux (fear) |

Keep iOS-only work small: shared Flutter code, the backend and Android go in Linux issues, so the Mac only builds, signs and checks on the simulators ([routing](docs/development/agents/README.md#routing)).

## Commands

Each app's guide has the full list. Run them from the app's folder:

```bash
cd apps/planner && uv sync && uv run pytest -n auto && uv run ruff check . && uv run ruff format --check .
cd apps/backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cd apps/mobile && dart format --set-exit-if-changed . && flutter analyze && flutter test
uv run --script scripts/check_contracts.py     # from the root, after a change to contracts/
uv run --script scripts/design_cards.py check   # from the root, after a change to design/ (render: design/cards/README.md)
uv run --script scripts/design_tokens.py       # from the root, after a new export to design/source/
cd deploy && docker compose build && ./drill.sh  # after a change to deploy/ or a Dockerfile (deploy/README.md)
```

Run the checks of every app you changed before you push. In the pull request, say which ones this machine couldn't run. Several sessions share a machine: use your own git worktree, database file and ports.

Pull request titles are Conventional Commits (`type(scope): summary`, with the type one of `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci` or `chore`). The `PR title` check enforces this.

## Rules

- **No real personal health data.** No real activities, heart rate, HRV, sleep, weight, food, cycle data, locations, emails or keys anywhere: code, fixtures, tests, logs, screenshots, captures or pull requests. Tests and fixtures build invented users and data.
- **Design before screens.** Every screen, sheet, dialog and state is built from its design card in `design/cards`, on Android and iOS, in dark and light. The goal is parity: the card's verdict is `matches`. A screen that no card covers is not built: hand the issue over and name the cards it needs ([dev worker, design cards](docs/development/agents/dev-worker.md#design-cards)). Small additions inside a screen that has a card, in its style (a row, a field, a message in an existing banner), are fine. Only a human approves a deviation from a card.
- **Multi-user isolation.** Every row a user owns carries `user_id`. Every query on user data goes through the backend's user-scoped repository layer. A new endpoint gets a case in the two-user isolation tests. The admin sees users and job health, never anyone's health data.
- **Privacy in logs and errors.** Logs record what ran and whether it worked, never values: no health values, keys, emails or cycle data in logs, error messages, notification payloads or fixtures.
- **Secrets.** Each user's Garmin and intervals.icu keys are stored encrypted with the server key (`PULSE_SECRET_KEY`, read from a file or the environment). They are shown afterwards only by their last 4 characters, and never logged, returned by the API or committed. Server-side secrets live in environment variables or files, never in the database or the repository. The encryption scheme and the account and token rules in architecture.md are human-only changes.
- **Every data source is optional.** With no Garmin, no phone health data and no MacroFactor, Pulse still works from check-ins and routine taps, and each score says what it is missing.
- **Portable SQL.** Migrations and queries use only what SQLite and Postgres both support (`ON CONFLICT`, not `INSERT OR REPLACE`; timestamps through one type; no SQLite-only functions). CI runs them on both.
- **Contracts first.** `contracts/openapi.yaml` is the source of truth for `/api/v1`. The Dart client is generated from it, never edited by hand. A change stays backward compatible with released app versions unless the issue says otherwise.
- **Ported code keeps parity.** A Rust module ported from `apps/planner` passes its fixtures in `contracts/fixtures/<module>/`. A change to a ported rule changes the Python, regenerates the fixtures and changes the Rust in the same pull request.
- **Any person, any goal.** Nothing about one person, one race, one routine or one place is hard-coded. Goals, dates, hours, activities, facilities, units and location are each user's settings.
- **Docs move with the code.** A change to a training or nutrition rule updates [docs/training-science.md](docs/training-science.md), and a change to a score updates [docs/pulse/scoring.md](docs/pulse/scoring.md), in the same pull request. A change to a decision in `docs/pulse/` updates that doc and its decision log.
- **Human-only paths.** Agents don't change the application or bundle ids, entitlements, signing, release workflows, `.github/workflows/claude-review.yml`, `docs/development/agents/` or repository settings ([the full list](docs/development/agents/dev-worker.md#human-only-changes)).
