# Product scope

Android and iOS from day one, the same features on both. Designs live in the screens canvas (<https://claude.ai/artifact/VaMmQhmqjkeCe2mEw1hbDg>); before a screen is built it becomes a design card in [`design/cards/`](../../design/cards/README.md) (development/agents/README.md, "Design cards"). "Card" below links a screen's card; "Needs design" means it has none yet and isn't built until it does.

## v1: daily scores and workouts

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Welcome | Onboarding | [Card](../../design/cards/welcome/README.md) |
| Sign in, server address, create account from invite | — | **Needs design** |
| Connect data (Garmin key, Health Connect / HealthKit permissions, MacroFactor, calibration progress) | Connect | [Card](../../design/cards/connect/README.md); the Garmin key entry sheet **needs design** |
| Today (recovery hero, strain, sleep, fuel, muscles, insights, timeline) | Today | [Card](../../design/cards/today/README.md) |
| Recovery detail | Recovery | [Card](../../design/cards/recovery/README.md) |
| Strain detail (activities list, zones, load) | Strain | [Card](../../design/cards/strain/README.md); activity rows open the workout views |
| Sleep detail | Sleep | [Card](../../design/cards/sleep/README.md) |
| Workout detail: outdoor with GPS (run) | Run detail · GPS | [Card](../../design/cards/run-detail/README.md) |
| Workout detail: indoor with power (ride) | Ride detail | [Card](../../design/cards/ride-detail/README.md) |
| Workout detail: strength (routine, template sets, muscle load) | — | **Needs design** (from "Log a routine") |
| Workout detail: walk / hike, swim, other | — | **Needs design** (sections from the run screen) |
| Train: muscle map, readiness list, weekly sets | Train | [Card](../../design/cards/train/README.md) (v1 shows routines, not the plan) |
| Log a routine | Log a routine | [Card](../../design/cards/log-routine/README.md) |
| Routines: list, edit a routine, map an exercise to muscles | — | **Needs design** |
| Morning check-in (with cycle symptoms when enabled) | Morning check-in | [Card](../../design/cards/check-in/README.md); the cycle fields **need design** |
| Insight evidence sheet | Insight evidence sheet | [Card](../../design/cards/insight/README.md) |
| Training zones | Training zones | [Card](../../design/cards/zones/README.md) |
| Settings index, account, devices, notifications, units, cycle tracking, data export, delete account | — | **Needs design** |
| Admin: users and invites | — | **Needs design** |
| Tab bar | TabBar | [Card](../../design/cards/tab-bar/README.md) |

## v2: plans, food and trends

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Fuel | Fuel | [Card](../../design/cards/fuel/README.md) |
| Trends | Trends | [Card](../../design/cards/trends/README.md) |
| Plans home, catalogue, setup flow, week view, planned session, plan detail, conflict sheet | — | **Needs design** (plans.md) |
| Today and Train with the plan's session of the day | Today, Train | Update the designs |

## v3: insights

| Screen | Card status |
| --- | --- |
| Learned correlations ("What your data shows") in full, with evidence | **Needs design** (Trends has the summary card) |
| Insight history and feedback ("useful / not useful") | **Needs design** |
| Notification inbox | **Needs design** |

## Not in scope

- Logging sets in Pulse.
- Swimming plans (swims only inside triathlon plans).
- Apple Watch or Wear OS apps.
- Social features.
