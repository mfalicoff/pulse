# Product scope

Android and iOS from day one, the same features on both. Designs live in the screens canvas (<https://claude.ai/artifact/VaMmQhmqjkeCe2mEw1hbDg>); before a screen is built it becomes a design card in [`design/cards/`](../../design/cards/README.md) (development/agents/README.md, "Design cards"). Screens nobody drew on the canvas are drafted by an agent from the design system in [`design/drafts/`](../../design/drafts/README.md) and become cards the same way. "Card" below links a screen's card; "Drafted" marks a card drafted by an agent; "Needs design" means it has none yet and isn't built until it does.

## v1: daily scores and workouts

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Welcome | Onboarding | [Card](../../design/cards/welcome/README.md) |
| Sign in, server address, create account from invite | Drafted | [Card](../../design/cards/sign-in/README.md) |
| Connect data (Garmin key, Health Connect / HealthKit permissions, MacroFactor, calibration progress) | Connect; Garmin key sheet drafted | [Card](../../design/cards/connect/README.md), [Garmin key sheet](../../design/cards/connect-garmin-key/README.md) |
| Today (recovery hero, strain, sleep, fuel, muscles, insights, timeline) | Today | [Card](../../design/cards/today/README.md) |
| Today on any past day (the day stepper: previous and next day, a date picker, swipe; no future days) | Today; day stepper drafted | [Card](../../design/cards/today-days/README.md) |
| Recovery detail | Recovery | [Card](../../design/cards/recovery/README.md) |
| Strain detail (activities list, zones, load) | Strain | [Card](../../design/cards/strain/README.md); activity rows open the workout views |
| Sleep detail | Sleep | [Card](../../design/cards/sleep/README.md) |
| Workout detail: outdoor with GPS (run) | Run detail · GPS | [Card](../../design/cards/run-detail/README.md) |
| Workout detail: indoor with power (ride) | Ride detail | [Card](../../design/cards/ride-detail/README.md) |
| Workout detail: strength (routine, template sets, muscle load) | Drafted | [Card](../../design/cards/strength-detail/README.md) |
| Workout detail: walk / hike, swim, other | Drafted | [Walk or hike](../../design/cards/walk-detail/README.md), [swim](../../design/cards/swim-detail/README.md), [other](../../design/cards/other-detail/README.md) |
| Fitness tab: the activity history by day with a sport filter, and Train as its first section (decided 2026-12-20) | Drafted | [Card](../../design/cards/fitness/README.md) |
| Train: muscle map, readiness list, weekly sets | Train | [Card](../../design/cards/train/README.md) (v1 shows routines, not the plan); opened from the Train section on Fitness |
| Log a routine | Log a routine | [Card](../../design/cards/log-routine/README.md) |
| Routines: list, edit a routine, map an exercise to muscles | Drafted | [List](../../design/cards/routines/README.md), [edit](../../design/cards/routine-edit/README.md), [map an exercise](../../design/cards/exercise-muscles/README.md) |
| Morning check-in (with cycle symptoms when enabled) | Morning check-in; cycle fields drafted | [Card](../../design/cards/check-in/README.md), [with cycle tracking](../../design/cards/check-in-cycle/README.md) |
| Insight evidence sheet | Insight evidence sheet | [Card](../../design/cards/insight/README.md) |
| Training zones | Training zones | [Card](../../design/cards/zones/README.md) |
| Settings index, account, devices, notifications, units, cycle tracking, data export, delete account | Drafted | [Index](../../design/cards/settings/README.md), [account](../../design/cards/settings-account/README.md), [devices](../../design/cards/settings-devices/README.md), [notifications](../../design/cards/settings-notifications/README.md), [units](../../design/cards/settings-units/README.md), [cycle tracking](../../design/cards/settings-cycle/README.md), [data export](../../design/cards/settings-export/README.md), [delete account](../../design/cards/settings-delete/README.md) |
| MacroFactor export and Workout Log import (history backfill, data-sources.md) | Drafted | [Card](../../design/cards/settings-import/README.md) |
| Admin: users and invites | Drafted | [Card](../../design/cards/admin/README.md) |
| Tab bar (Today, Fitness, Fuel, Sleep, Trends) | TabBar; Fitness in place of Train drafted | [Card](../../design/cards/tab-bar/README.md), [with Fitness](../../design/cards/tab-bar-fitness/README.md) (replaces it once built) |

## v2: plans, food and trends

| Screen | Canvas artboard | Card status |
| --- | --- | --- |
| Fuel | Fuel | [Card](../../design/cards/fuel/README.md) |
| Trends | Trends | [Card](../../design/cards/trends/README.md) |
| Plans home, catalogue, setup flow, week view, planned session, plan detail, conflict sheet | Drafted | [Plans home](../../design/cards/plans/README.md), [catalogue](../../design/cards/plan-catalogue/README.md), [setup flow](../../design/cards/plan-setup/README.md), [week view](../../design/cards/plan-week/README.md), [planned session](../../design/cards/planned-session/README.md) and its [move or skip sheet](../../design/cards/planned-session-move/README.md), [plan detail](../../design/cards/plan-detail/README.md), [conflict sheet](../../design/cards/plan-conflict/README.md) |
| Today and Train with the plan's session of the day | Today, Train; plan's session drafted | [Today with a plan](../../design/cards/today-plan/README.md), [Train with a plan](../../design/cards/train-plan/README.md) |

## v3: insights

| Screen | Card status |
| --- | --- |
| Learned correlations ("What your data shows") in full, with evidence | Drafted: [list](../../design/cards/correlations/README.md), [one pattern's evidence](../../design/cards/correlation/README.md) (Trends has the summary card) |
| Insight history and feedback ("useful / not useful") | Drafted: [card](../../design/cards/insights/README.md) |
| Notification inbox | Drafted: [card](../../design/cards/inbox/README.md) |

## Not in scope

- Logging sets in Pulse.
- Swimming plans (swims only inside triathlon plans).
- Apple Watch or Wear OS apps.
- Social features.
