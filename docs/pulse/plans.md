# Training plans (v2)

Pulse runs training plans for running, cycling and triathlon. A user can have several active at once (for example a 10K plan and an FTP plan), and the plans know about each other: they share one week, one load budget and one recovery picture. A triathlon is one plan covering three sports. Swimming plans are out of scope for now; swims exist only inside triathlon plans.

tri-planner already does the hard part for triathlon: phases counted back from race day, weekly hours, a session library, and a weekly CP-SAT solve that fits sessions around windows, facilities, other activities, strength, daylight and weather, re-planning after missed sessions and red days. v2 generalises that from "one triathlon season" to "any set of plans".

## Concepts

- **Plan:** a goal, a sport or sports, a start date, an end (a race date, a target date, or open-ended), and a priority.
- **Goal types:**
  - **Event:** a race on a date, optionally with a target time. Phases are counted back from it.
  - **Performance:** reach a number by a date or as soon as possible: 5K time, FTP, threshold pace.
  - **Habit / base:** run 3 times a week, build to 150 km a month, return to running.
- **Plan template:** a plan type from the catalogue below, with its phases, session library, progression rules and the inputs it asks for.
- **Week:** one solved week holds the sessions of every active plan, plus the user's strength routines and other activities.

## Several plans at once

All active plans feed **one weekly solve** (the existing scheduler), not one solve per plan:

1. **Load budget.** The week's total load target is set across all plans from fitness, fatigue and the ramp limit (acute:chronic within 0.8–1.3, weekly ramp under ~7 TSS/day per week). Each plan asks for a share; the **primary** plan gets its key sessions first, a **secondary** plan fills what is left and slows its progression when the budget is short.
2. **Hard days across sports.** The no-two-hard-days-running rule counts every sport: a run interval session and a bike VO2max session are both hard. Long sessions of different plans never fall on the same day unless the user allows it.
3. **Legs are shared.** Running, cycling and leg strength draw on the same muscles (scoring.md, muscle readiness): a hard ride before a key run is penalised exactly like leg strength before it (tri-planner's tired-legs rule, now fed by leg readiness).
4. **Phases line up.** When a primary plan is in taper or a recovery week, secondary plans hold their volume too. A secondary plan never peaks against the primary's race.
5. **Conflicts are shown, not hidden.** When the week can't hold every plan's key sessions, the solver drops by priority and the week says which plan gave something up and why (tri-planner's drops and decisions).
6. **Same-sport plans are refused or merged:** two running plans at once are merged into one with the earlier goal as the event and the other as a secondary target. A triathlon plan already includes running and cycling, so a separate running plan alongside it becomes a secondary target inside the triathlon plan.

Changing priorities, pausing or ending a plan re-solves the weeks ahead; past weeks keep what was planned.

## Running plans (catalogue)

Like the plan choice in running apps such as Runna: the user picks a goal, the plan asks a few questions, and the paces come from their own fitness.

| Plan | Goal type | Length | Inputs |
| --- | --- | --- | --- |
| Start running (to 5K) | Habit | 8–10 weeks | Days a week, current ability (run-walk) |
| First 5K / 10K | Event or open | 6–10 weeks | Race date (optional), days a week |
| 5K / 10K personal best | Performance or event | 8–12 weeks | Recent race or time trial, target time |
| Half marathon | Event | 10–16 weeks | Race date, target time, long-run day |
| Marathon | Event | 14–20 weeks | Race date, target time, long-run day, peak weekly distance |
| Base building | Habit | open | Days a week, weekly distance to reach |
| Return to running | Habit | 4–8 weeks | Weeks off, injury notes (uses tri-planner's limited-running rules) |

- **Session types:** easy, long, recovery, tempo, threshold intervals, VO2max intervals, hills, strides, progression, race pace, time trial.
- **Paces** from threshold pace or critical speed (Garmin and recent runs), checked against a recent race; re-estimated every 4 weeks and after any time trial or race. Target-time realism check as in tri-planner's goal time.
- **Progression:** long run +10% a week at most, a lighter week every 3rd or 4th week, intensity share around 80/20.
- **Treadmill and terrain** versions of each session (tri-planner's workout variants).

## Cycling plans (catalogue)

| Plan | Goal type | Length | Inputs |
| --- | --- | --- | --- |
| FTP builder | Performance | 6–12 weeks | Current FTP, hours a week, indoor or outdoor |
| Endurance base | Habit | open | Hours a week, longest ride to reach |
| Gran fondo / century | Event | 10–16 weeks | Event date, distance and climbing, target time optional |
| Climbing | Performance or event | 8–12 weeks | Target climb or event, weight optional |

- **Session types:** endurance, recovery, tempo, sweet spot, threshold, VO2max, anaerobic, sprints, long ride, FTP test (ramp or 20 min).
- **Targets** in watts from FTP (Coggan zones), heart rate when there is no power meter.
- Indoor sessions are structured workouts sent to the watch or the trainer through intervals.icu.

## Triathlon plans

tri-planner's existing plans, unchanged: sprint to full distance, counted back from race day, with its phases, session library, race week and goal time.

## Screens to design (design cards needed before building)

- Plans home: active plans with priority, progress and the week's load split by plan.
- Plan catalogue: running, cycling, triathlon; each type's description and length.
- Plan setup flow: goal, date, target, days and hours, long-session day, priority against existing plans.
- Week view: sessions of every plan on one calendar, each tagged with its plan; drops and trade-offs.
- Session detail (planned): targets in the user's zones, purpose, send to watch, move or skip.
- Plan detail: phases timeline, weekly targets, goal realism, pause or end.
- Conflict sheet: what was dropped and which plan gave it up.

These are drafted by an agent from the design system, with Today and Train showing the plan's session of the day; a human reviews the cards before they're built ([product-scope.md, v2](product-scope.md#v2-plans-food-and-trends)).
