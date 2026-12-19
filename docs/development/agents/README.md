# Agent pipeline

Claude Code works through Linear issues on its own, in bundles that each ship as one pull request. It is Penny's pipeline (mfalicoff/penny, `docs/development/agents/`) with Pulse's platforms: Rust, Flutter, the iOS-only work and the Python planner.

```
Linear Todo + agent-ready (project "Pulse")
  → Pulse orchestrator (a long-lived session on worker, woken hourly and after every merge)
  → a bundle per pool (up to 10 issues on Linux, up to 5 on the Mac), one member dev session per issue, in parallel on fear, the Mac only for work that needs macOS
  → each member pushes its branch; one integrator session merges them into bundle/<id>
  → one pull request for the bundle
  → Claude review workflow (sets the claude-review status)
  → dev session fixes review comments and CI failures
  → dev session squash-merges once every check is green
  → Linear moves the issues to Done; the dev session wakes the orchestrator
```

| Part | Where it lives |
| --- | --- |
| Orchestrator | A long-lived Claude Code session named "Pulse orchestrator" on worker (Linux), the only thing worker runs, woken by a scheduled task bound to it. See [orchestrator.md](orchestrator.md). |
| Dev worker | A Claude Code session on a bridge machine, following [dev-worker.md](dev-worker.md) |
| Reviewer | [`.github/workflows/claude-review.yml`](../../../.github/workflows/claude-review.yml), following [reviewer.md](reviewer.md) |

## Using it

1. Write the issue in the **MAZ** team, in the **Pulse** project (v2 and v3 work in **Pulse v2** and **Pulse v3**). [../../pulse/work-breakdown.md](../../pulse/work-breakdown.md) lists the issues to create, with their labels and dependencies.
2. Add the **Platform** labels it touches:
   - `backend`: Rust, `apps/backend`, migrations, the API contract
   - `mobile`: Flutter and Android, `apps/mobile`; runs on Linux
   - `ios`: work that needs Xcode, the iOS simulators, HealthKit or iOS entitlements; runs on the Mac
   - `planner`: Python, `apps/planner`, fixtures generated from it
   - `design`: design cards in `design/cards`
   - `infra`: CI, deployment, docs
   
   If you leave them off, the orchestrator guesses and adds them.
3. Add "blocked by" relations for the dependencies.
4. Move it to **Todo** and add **`agent-ready`**.

The orchestrator only picks up Todo issues labelled `agent-ready`. It skips issues labelled `needs-human` and issues blocked by an issue that is still open. It finishes Pulse before Pulse v2, and Pulse v2 before Pulse v3. Within a project it goes by priority, then by the oldest issue first.

## Routing

| Worker | Machine | Runs |
| --- | --- | --- |
| `worker:fearful` | fearful, the Mac, **last resort** | only what can't run on Linux: iOS builds, the iOS simulators, HealthKit, signing and entitlements, and phase 2 of two-phase issues |
| `worker:fear` | fear, the powerful Linux desktop, the main machine | everything that runs on Linux, first: dozens of sessions at once, Android emulators included |

Linux comes first: fear takes all Linux work (while it is offline, that work waits), and the Mac gets only work that needs macOS (iOS simulators and Xcode don't run on Linux). Keep iOS-only work small: put the shared Flutter, backend and Android parts in Linux issues or phase 1, so the Mac only builds, signs and checks on the simulators. iOS-only work is never sent to Linux: it waits until the Mac is free and online. Flutter work that isn't iOS-specific runs on Linux even when the screen will also ship on iOS; the iOS check of the screen happens in its own `ios` issue or in phase 2.

## Bundles

Each pool (ios on fearful; everything else on fear) has at most one bundle open at a time: up to 10 issues on Linux, 5 on the Mac, none of which clash. Two issues clash when they change the same screens or feature folder, or when both touch shared contract files: `contracts/planner.yaml`, `contracts/fixtures` or `design/tokens.json`. Two exceptions: up to three issues that add migrations to different tables may share a bundle (migrations are timestamped files), and up to three that add different paths and schemas to `contracts/openapi.yaml` may too (the integrator regenerates the Dart client). Two that touch the same table, or the same path or schema, clash. Member sessions work their issues in parallel and push branches without pull requests. When every member is ready or handed over, the orchestrator starts an integrator session that merges the branches into `bundle/<id>`, runs the checks, opens one pull request with a `Fixes` line per issue, handles the review and merges it.

Sessions at once per machine: fear 20, fearful 2. worker runs the orchestrator and no dev sessions. Each session gets its own worktree, test database and ports, and its own emulator or simulator.

## Ported code

While Python is ported to Rust (../../pulse/architecture.md, "Rust first, ported gradually"), each port issue first has its fixtures generated from `apps/planner` (a `planner` issue), then the Rust issue makes them pass. A rule change touches the Python, the fixtures and the Rust together, in one pull request.

## Follow-ups

As in Penny: a dev worker does related work in its own pull request and posts a `Follow-up:` comment only for what it can't do there ([format](dev-worker.md#follow-ups)). The orchestrator adds it to an existing issue, creates an issue in Backlog (never `agent-ready`), or skips it, and replies under it.

## Design cards

On a screen with a design card, the goal is parity: the card's verdict is `matches`, checked by Flutter golden tests against the card's render. Agents never approve a deviation. A dev worker that can't close a difference posts a `Design decision:` follow-up, and the orchestrator files it with `needs-design-decision`, never `agent-ready`.

New screens are designed before they're built. A dev worker never invents a screen that no card covers; it hands the issue over. [../../pulse/product-scope.md](../../pulse/product-scope.md) lists which screens have designs and which need cards first.

## When it stops

The pipeline adds `needs-human`, comments on the issue and stops when:

- the reviewer requests changes three times;
- CI keeps failing after three attempts to fix it;
- the change needs a human-only path ([dev-worker.md](dev-worker.md#human-only-changes));
- the dev session ends without a merged pull request.

To retry, fix whatever stopped it, remove `needs-human` and the `worker:*` label, and move the issue back to Todo.

## Setup it needs

- The `CLAUDE_CODE_OAUTH_TOKEN` repository secret for the review workflow (`claude setup-token`, then `gh secret set CLAUDE_CODE_OAUTH_TOKEN`).
- The GitHub `agent` label.
- The Linear labels: the Platform labels above, `agent-ready`, `needs-human`, `needs-design-decision`, `design-approved`, `worker:fearful`, `worker:fear`.
- The bridge machines online with Remote Control running in their `pulse` checkouts, each with its toolchain: Rust stable, Flutter stable with the Android SDK, uv and Python 3.12, Postgres for the database tests (or Docker/Podman), Android emulators on fear; Xcode and the iOS simulators on fearful.
- A bridge environment per machine for the `pulse` checkout; their environment ids go into the orchestrator's standing instructions.
