# Product scope

Android and iOS from day one, the same features on both. Designs live in the screens canvas (<https://claude.ai/artifact/VaMmQhmqjkeCe2mEw1hbDg>); before a screen is built it becomes a design card in `design/cards/` (development/agents/README.md, "Design cards").

## v1: daily scores and workouts

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Welcome | Onboarding | Designed |
| Sign in, server address, create account from invite | — | **Needs design** |
| Connect data (Garmin key, Health Connect / HealthKit permissions, MacroFactor, calibration progress) | Connect | Designed (replace the Hevy row; add the Garmin key entry sheet) |
| Today (recovery hero, strain, sleep, fuel, muscles, insights, timeline) | Today | Designed |
| Recovery detail | Recovery | Designed |
| Strain detail (activities list, zones, load) | Strain | Designed; activity rows open the workout views |
| Sleep detail | Sleep | Designed |
| Workout detail: outdoor with GPS (run) | Run detail · GPS | Designed |
| Workout detail: indoor with power (ride) | Ride detail | Designed |
| Workout detail: strength (routine, template sets, muscle load) | — | **Needs design** (from "Log a routine") |
| Workout detail: walk / hike, swim, other | — | **Needs design** (sections from the run screen) |
| Train: muscle map, readiness list, weekly sets | Train | Designed (v1 shows routines, not the plan) |
| Log a routine | Log a routine | Designed |
| Routines: list, edit a routine, map an exercise to muscles | — | **Needs design** |
| Morning check-in (with cycle symptoms when enabled) | Morning check-in | Designed; add the cycle fields |
| Insight evidence sheet | Insight evidence sheet | Designed |
| Training zones | Training zones | Designed |
| Settings index, account, devices, notifications, units, cycle tracking, data export, delete account | — | **Needs design** |
| Admin: users and invites | — | **Needs design** |
| Tab bar | TabBar | Designed |

## v2: plans, food and trends

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Fuel | Fuel | Designed |
| Trends | Trends | Designed |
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
