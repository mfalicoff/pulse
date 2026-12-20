# Pulse design docs

Pulse is a self-hosted, multi-user health and training app for Android and iOS, in the spirit of Bevel. It reads a Garmin watch, MacroFactor (food and workouts) and the phone's health store, turns them into daily scores (recovery, strain, sleep, fuel, muscle readiness, fitness), explains them, and, from v2, runs training plans.

This repository is a fork of [tri-planner](https://github.com/mfalicoff/tri-planner). Pulse keeps tri-planner's training science, readiness baselines, load model and planner, and puts a Rust backend and a Flutter app around them, porting the Python code to Rust a piece at a time.

## Documents

| Document | What it decides |
| --- | --- |
| [architecture.md](architecture.md) | Components, the Rust-first gradual port, multi-user accounts, storage, the planner contract, deployment |
| [data-sources.md](data-sources.md) | Garmin, Health Connect and HealthKit, MacroFactor food and workouts, routine taps, intervals.icu |
| [scoring.md](scoring.md) | The scoring engine on tri-planner's model: TSS load, recovery, strain, sleep, fuel, muscle readiness, zones, workout metrics, the menstrual cycle |
| [plans.md](plans.md) | v2: several training plans at once that know about each other; running, cycling and triathlon plans |
| [notifications.md](notifications.md) | Push notifications and the "which routine?" prompt (local notifications for now) |
| [product-scope.md](product-scope.md) | v1, v2 and v3, screen by screen, and the designs still missing |
| [work-breakdown.md](work-breakdown.md) | Milestones and the issues to create for the agent pipeline |
| [../development/agents/README.md](../development/agents/README.md) | The agent pipeline (orchestrator, dev workers, reviewer), adapted from Penny |

Outside the repository:

- Model of how training, nutrition, sleep and the metrics affect each other: <https://claude.ai/artifact/1ffffwd1x8qGtnz2G8EUrU>
- Design system "Pulse" (tokens, components, motion): <https://claude.ai/artifact/9or6qGRkNHgmzPY4gPqrWn>
- App screens (design canvas, 17 artboards): <https://claude.ai/artifact/VaMmQhmqjkeCe2mEw1hbDg>

## Decision log

| Date | Decision | Why |
| --- | --- | --- |
| 2026-12-18 | Name: **Pulse** | Own name and look; nothing copied from Bevel |
| 2026-12-18 | Fork tri-planner and build on the fork | It already has Garmin sync, readiness, load, zones, nutrition and the planner |
| 2026-12-18 | Backend in **Rust**, ported gradually ("Rust first"): Rust owns data, sync, scores and the API from day one; the Python planner runs as an internal service until it is ported, the OR-Tools scheduler last | A typed, single-binary backend for a critical app, without waiting on the solver port |
| 2026-12-18 | App in **Flutter**, Android and iOS from day one | One codebase; Health Connect and HealthKit both reachable |
| 2026-12-18 | **Multi-user** per server | Unlike tri-planner, several people share one instance |
| 2026-12-18 | **SQLite** now, **Postgres** later | sqlx supports both; SQL stays portable (architecture.md) |
| 2026-12-18 | Instants stored as **`BIGINT` Unix milliseconds** (UTC); one sqlx `Any` code path, queries checked at compile time against SQLite and tested on both databases | Integers read and compare the same on SQLite and Postgres through the `Any` driver; sqlx's compile-time check covers one database only |
| 2026-12-18 | Server reached through **Caddy behind Tailscale** | Private network; nothing exposed to the internet |
| 2026-12-18 | Scoring engine **built on tri-planner's model** (TSS load, readiness baselines) | One engine, already tested against the science doc |
| 2026-12-18 | Garmin through Garmin's official **Personal API**, one key per user | What tri-planner uses; no unofficial library |
| 2026-12-18 | Workouts come from **MacroFactor Workouts**; no set logging in Pulse | The user logs there. No automatic route to sets exists (MacroFactor blocked third-party sign-in in May 2026), so a one-tap **routine** gives muscles and template sets; the session itself arrives through Health Connect / HealthKit and Garmin |
| 2026-12-18 | Food timestamps come through Health Connect / HealthKit | Nutrient samples carry a time (entry or sync time), good enough for meal timing |
| 2026-12-18 | Scope: v1 daily scores and workouts, v2 plans (running, cycling, triathlon; several at once), v3 insights | product-scope.md |
| 2026-12-18 | Swimming plans out of scope (swim stays inside triathlon plans only) | Not enough domain knowledge to design them yet |
| 2026-12-18 | Menstrual cycle tracking included, opt-in | scoring.md |
| 2026-12-18 | **Local notifications** only for now; no push service | Simplest: no Firebase or Apple push key. Server events can arrive late on iOS; server push can be added later (notifications.md) |
| 2026-12-18 | Design cards are **rendered from the canvas** by `scripts/design_cards.py`, every state in dark and light; the **light theme is derived from the tokens** | The canvas draws dark only; each token has a light value and the brand book states the light theme's one structural rule (card hairlines), so a light drawing per screen would only repeat them. A light screen the tokens can't fix is a design decision for a human (design/cards/README.md) |
| 2026-12-18 | Account rules: passwords **8 to 256** characters; invites last **7 days** by default (1 to 30); refresh tokens last **60 days**, renewed at each rotation | Long enough that a phone in regular use never signs out, short enough that a lost device's token expires; set by a human for MAZ-491 (architecture.md, Multi-user) |
| 2026-12-18 | CI **publishes** `pulse-api` and `pulse-planner` to GHCR on pushes to master (`:master` and `:sha-<commit>`), as **public** packages | Operators pull with `docker compose pull`, no login (deploy/README.md); set by a human |
| 2026-12-18 | The v1 screens nobody drew on the canvas are **drafted by an agent** from the design system (`design/drafts`), as cards a human reviews before they're built | No one will draw them on the canvas; the design system and the designed screens give enough to draft them in the same style (design/drafts/README.md) |
| 2026-12-18 | The v2 **plans screens**, and Today and Train with the plan's session of the day, are drafted by an agent too | Nobody will draw them on the canvas either; set by a human for the plans design step (plans.md, Screens to design) |
| 2026-12-19 | Secrets per user: **XChaCha20-Poly1305** with the user id and kind as associated data; server key = **32 random bytes, base64**, from `PULSE_SECRET_KEY_FILE`; stored as `v1:<key id>:…`, rotation later; last 4 in plain text | Misuse-resistant random nonces; a stolen row can't be replayed into another account; a versioned format leaves room for rotation; set by a human for MAZ-493 (architecture.md, Multi-user) |
| 2026-12-19 | Cycle data **encrypted** with the per-user secrets scheme (kind `cycle`); **refused** when the server has no key; accepted only while cycle tracking is on | Health data this sensitive is never stored in plain text; set by a human (scoring.md, Menstrual cycle) |
| 2026-12-19 | Sign-in limits: **20 attempts at once, then 10 a minute** per client address (sign-up, sign-in and refresh together); **10 wrong passwords in 15 minutes lock** that email's sign-in for **15 minutes**; each a server setting | Slows password guessing without locking out a phone that's already signed in; set by a human for MAZ-564 (architecture.md, Multi-user) |
| 2026-12-20 | The server key may also come from the variable **`PULSE_SECRET_KEY`**; setting it and `PULSE_SECRET_KEY_FILE` together **refuses to start**; the file stays the recommended way | Some deployments can only set variables; refusing both means nobody wonders which key is in use. Set by the owner for MAZ-655 (architecture.md, Multi-user) |
| 2026-12-20 | Changing the password **signs out every other device**; the device that changed it stays signed in | A password change is often meant to lock out a lost phone or a leaked session; set by a human for MAZ-644 (architecture.md, Multi-user) |
| 2026-12-20 | Training-load state on Strain from the **weekly ramp and form**: Overreaching (form < −30 or ramp > 8), Building (ramp 2 to 8), Maintaining (within 2), Detraining (ramp < −2), each a setting; Garmin's **all-day stress doesn't count toward strain** and the Strain card's "Day stress" row is removed | Set by the owner. The thresholds line up with the planner's deep-fatigue and fast-ramp limits; stress isn't training load on the TSS scale (scoring.md, Fitness trend and Strain; training-science.md, Training load) |
| 2026-12-20 | Plans: **one active primary** at a time (the earliest goal promoted when it pauses or ends); a plan of a sport already planned is **refused unless the user merges it**; the weeks ahead are solved **at once after a plan or planning-settings change and once a day**, not after each sync (the adaptation rules will ask for it) | The rules plans.md sets, made concrete for the plan model (plans.md, "The plan model" and "When the weeks are solved") |
| 2026-12-20 | The adaptation rules run **after each Garmin sync, phone upload with a workout and MacroFactor import with workouts, and once a day** (`plan_adapt`); the weeks are solved again only when a rule changed something | New training or readiness reaches the plan the same day, without a solve after every sync |
| 2026-12-20 | The **Train tab becomes Fitness**: the activity history (every workout by day, newest first, loading more as it scrolls, with a sport filter), with Train (muscle readiness, the next routine, Log a routine, routines) as a **section at its top** that opens the Train screen. **Today steps back** to any past day (previous and next day, a date picker, swipe), never forward; Recovery, Strain and Sleep opened from a past day show that day | Set by the owner; the cards are drafted for the owner's review (product-scope.md; design/cards: fitness, tab-bar-fitness, today-days). A section keeps readiness and the history on one scroll, where a segmented control would hide one of them |
| 2026-12-20 | An optional **"Sex for calculations"** setting (Male, Female or **Not set**, the default) weights Banister's TRIMP; Not set uses the **average** of the men's and women's coefficients. It is a section of the per-user settings, picked in place on the Settings index, exported and never logged | Set by the owner. One pair for everyone overstated women's TRIMP at high intensity; the average keeps an unset account within half the gap either way (scoring.md, What a workout did) |
| 2026-12-20 | Zone thresholds: Pulse works out **max HR** (the highest seen per sport over 12 months) and **resting HR** (a 7-night average from sleep) **as suggestions the user accepts**, never on its own; a threshold from a test or race names its **protocol or distance from a short list**; a weigh-in names **its app for a few known ones**, else "From Health Connect" or "From Apple Health" | Set by the owner, so the zones screen can say where each value came from without changing zones behind the user's back (scoring.md, Zones) |
