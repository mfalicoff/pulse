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

### How the one solve shares the week

`pulse-api` sends every active plan's week to `/solve-week`, the primary's first; the planner (`multi_plan.py`, the science and figures in [training-science.md, "Several plans"](../training-science.md#several-plans)) builds one set of sessions from them and solves it once:

- **Ids.** The primary plan's sessions keep their ids; a secondary plan's carry the plan's id before a `/` (`plan-2/run-1`). Each placement and drop names its plan (`plan_id`), and the week's edits name a session by that id.
- **Load budget.** From the last 42 days' load: fitness, and the most the week may add up to (acute:chronic at most 1.3, fitness rising at most about 7 a week). When the plans' sessions add up to more, the secondary plans' easy sessions are shortened, then left out, the last plan's first; key sessions and the primary plan's stay. Too little history sets no budget.
- **Phases.** The primary plan's recovery week cuts a secondary plan's easy sessions to 70%; its taper and race week make every secondary session easy and cut its long ones.
- **Hard days and long sessions** count every plan: one hard session and one long session a day, and the back-to-back cost between hard days whatever their sport. Allowing long sessions of different plans on one day is not built yet.
- **Legs.** A hard ride, run or brick of one plan the same day or the day before a key ride, run or brick of another is tired legs, priced as leg strength before a long session. It reads the planned sessions; leg readiness (scoring.md) doesn't feed it yet.
- **Conflicts.** A primary plan's session costs more to drop than any secondary one's, so the secondary plan gives up first. Its drops start with its name ("Harbour Sprint gave this up."), the budget's say so, and a line under Trade-offs names what each plan gave up.

### The plan model

How `pulse-api` stores and changes plans (`apps/backend/src/plans.rs`, `/api/v1/plans` in `contracts/openapi.yaml`):

- **A plan** has a name, a sport (`run`, `bike` or `triathlon`), a goal type, its goal's details, a start date, an end date (the event's date, the date a performance is aimed for, or none for an open-ended plan), a priority and a status (`active`, `paused` or `ended`). A triathlon plan is an event plan with its distance (sprint to full, or custom legs), 6 to 52 weeks long. The goal's fields depend on its type: an event takes its name, distance and target time; a performance takes what it measures (a race time over a distance, FTP for cycling, threshold pace for running) and its target; a habit takes sessions, distance or hours a week. Nothing is assumed about the user: every goal, date and number is theirs.
- **Priorities.** While any plan is active, exactly one active plan is primary. A new plan is primary when it asks to be or when no other plan is active, secondary otherwise. Making a plan primary makes the others secondary. Making the primary secondary, pausing it or ending it makes the active plan whose goal comes first (the earliest end date, open-ended last) the primary. A paused or ended plan is secondary; a plan resumed while no other is active is primary. The only active plan can't be made secondary.
- **One plan per sport.** A plan whose sport overlaps a plan that is active or paused is refused, naming the reason, unless the user chooses to merge it: two plans of one sport become one, with the earlier goal as the plan's goal and the other as a secondary target (the plan's weeks are built again when its goal changes); a running or cycling plan alongside a triathlon becomes a secondary target inside the triathlon; a new triathlon plan takes in the running and cycling plans already there, which end as merged into it. Secondary targets are stored with the plan for the shared solve (V2-3) to read.
- **Ending is final.** An ended plan keeps its history and can only be renamed. A paused plan can be resumed.
- **Planning settings.** Each user's planning settings are tri-planner's settings (training windows, commute, facilities and their hours, other activities, strength routines, the soft-rule choices), stored per user. The fields Pulse holds itself (time zone, units, thresholds and the race) are not part of them: each solve writes them from the user's settings, zones and plans. The app's time zone, sent with each plan request, is kept as the clock the week solves run on.
- **Running templates.** A running plan can name a template from the catalogue ("Running plans (catalogue)" below) with its inputs: runs a week, the long-run day, the distance, the weekly distance (the marathon's peak, base building's target), the minutes the runner can run now, weeks off and a recent race or time trial. They are stored in the goal. The template, not the goal type, decides which goal types, lengths and fields the plan takes (the table in `PlanGoal`'s description in `contracts/openapi.yaml`), and `/api/v1/plans` refuses anything else field by field, with the planner's own ranges. A running plan without a template keeps the goal-type rules and has no weeks.
- **Weeks.** A triathlon plan's weeks, and a running plan's with a template, are built by the planner (`/build-plan`, a `race` goal or a `run` goal) and stored with the plan. Cycling plans have none until their catalogue (V2-5). New planning settings build the weeks again from the current week on, keeping the weeks before as they were planned. The build reads the thresholds in force, as a solve does, and answers with the goal time's realism check (training-science.md, "Goal time"), stored with the weeks.
- **What the screens read.** Each plan is served with its phases (runs of weeks in one phase), each week's targets (hours, sessions, the longest, projected TSS) as past, this week or ahead, its progress on the user's date ("week 4 of 17", the phase, the weeks left) and its goal check. The setup flow previews a plan before it starts (`POST /api/v1/plans/preview`): the rules applied to a copy of the user's plans, the weeks built and the first week solved with the other active plans, as the week solve would, with nothing stored.

### When the weeks are solved

The `week_solve` job (`apps/backend/src/plans/job.rs`) solves the current week, the next one and any later week already solved, each with the active plans' weeks, the week's edits and pins as last solved, and the user's own data (readiness, what was done, recent load). Past weeks are never solved again. It runs:

- **at once after a change that moves the weeks ahead:** a plan started, merged, paused, resumed or ended, a priority changed, or the planning settings saved;
- **at once after a change of units or zones** (the units saved, a zone set-up saved or a suggested threshold accepted), as the workouts' targets are written in them;
- **once a day for each user**, staggered like every job, so each day's solve carries what was done and the day's readiness into the week, and the next week appears.

After a sync, the adaptation rules add their changes to the week's edits and ask for the same job; a sync alone doesn't re-solve. They run as the `plan_adapt` job (`apps/backend/src/plans/adapt.rs`), at once after each Garmin sync, each phone upload with a workout (or a deleted record) and each MacroFactor import with workouts, and once a day for each user. It sends `/adapt` this week and the next as last solved (the next only when solved with the same plan) with the morning's signals: readiness over the 7 days to today, and form and the ramp to yesterday once there are 42 days of training. Each change goes into its week's edits, and the week solve is asked for at once when there was any. Two signals aren't sent yet: what happened to each placed session (Pulse doesn't match activities to planned sessions, so the missed-session rule doesn't act) and under-fuelling (its reading of intake isn't ported). The rules read the edits, so each acts at most once per week and session however often the job runs. With several active plans, `/adapt` is sent the week's first plan (the primary's) with every plan's placements. Each week is solved once over every active plan that has a week then (see "How the one solve shares the week"). A week with no plan's week is solved with none only when it was solved before, so a plan paused or ended leaves the weeks ahead.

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

### How the catalogue plans

The planner builds a running plan from a `run` goal (`/build-plan`, `RunGoal` in `contracts/planner.yaml`; `apps/planner/src/tri_planner/running.py`, the science and figures in [training-science.md, "Running plans"](../training-science.md#running-plans)):

- **A template and its inputs.** The goal names its template (`start-running`, `5k-10k`, `personal-best`, `half-marathon`, `marathon`, `base-building`, `return-to-running`), its start, and how it ends: a race date (an event), an end date (a performance's date or a habit's end), or neither (the template's usual length from the inputs, or 52 weeks ahead for open-ended base building). The inputs are runs a week, the long-run day, the distance (5 or 10 km), the weekly distance (the marathon's peak, base building's target), the minutes the runner can run now (start running), weeks off (return to running) and a recent race or time trial. A date outside the template's length, a race for a template without one, or a half marathon or marathon without its race is refused, naming the rule.
- **Weeks in minutes.** A running plan's weeks hold its runs (and strength from the planning settings); their length comes from the runner's recent running and the inputs, not the triathlon hours range. The week and the long run grow 10% a week at most, every 4th week of Base and Build is lighter, and at most two hard sessions a week keep the running about 80/20.
- **The end.** An event's race week holds the race (as a triathlon's does) after a short race-pace session and a shakeout the day before; a first 5K or 10K or a personal best without a race ends with a time trial over its distance; start running ends with 5 km without stopping.
- **The long-run day** is a soft rule: the long run goes there when it has room, and Trade-offs says when it doesn't.
- **Goal time.** `/build-plan` answers with the goal time's realism check (`goal_check`, the same as a triathlon's, with the run as its one leg) for any plan with a goal time: today's estimate, the best the weeks left can reach and a goal they can.
- **In the shared solve** a running plan is one more plan's week: its runs count in the load budget, hard days, long sessions and shared legs like any other.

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

### The week as the app reads it

`GET /api/v1/plan-weeks/{week_start}` (`apps/backend/src/plans/week.rs`) serves a week's last solve, for the week view, the planned session, the conflict sheet, plans home's load split and the session of the day on Today and Train. It turns the planner's answer into the API's own shape, so the app never reads the internal planner contract:

- **Sessions** on their dates, by day then start, each tagged with its plan (`plan_id`), with its window and start, its minutes (commute legs included), whether it is key, long, a test, indoor, on a commute or away, what moved or shortened it, and its workout. The workout's targets are the planner's, in the user's units and the zones in force when the week was solved; a change of units or zones solves the weeks ahead again, so they follow.
- **Load.** Each session's projected TSS from its minutes and intensity (hours × IF² × 100, as in [scoring.md, "Training load"](scoring.md#training-load-from-tri-planner); `load::placement_tss`), rounded; each plan's share and the week's total are the sums of their sessions'. The week's **load budget** (the "of 462 TSS"), from the planner's answer (`budget`, the solve's `multi_plan.budget`, with one plan or several), rounded, with the fitness it comes from and whether the week's load is within it ("within your ramp"). With one plan the budget is only reported; with several it also fits the secondary plans to it. It is absent when the last 42 days' load sets none, and for a week solved before the planner reported it, until the week is solved again.
- **Plans** the week was solved with, the primary first: the plan's name and sport as the user's plans hold them now, its priority then, its phase, the week's number in the plan and how many weeks it has.
- **Drops and trade-offs.** Each dropped session with the plan that gave it up and why, the Trade-offs lines, and the pins the solve couldn't keep.

A week never solved is not found; the app shows it as a week with no plan.

### Moving or skipping a session

The planned session's move or skip sheet (`apps/backend/src/plans/moves.rs`) moves a session to another day of its week, or skips it this week, and the week solve re-plans the rest around it:

- **The days.** `GET /api/v1/plan-weeks/{week_start}/sessions/{session_id}/moves` lists each day of the week that isn't over (on the clock of the week solves), other than the session's own. For each, a dry run of the week's solve with the session pinned to that day says whether it fits there and, when it doesn't, why (the planner's reason: a hard rule, a closed place, no room, no window that day). When it fits, it lists what the rest of the week does about it: each other session moved to another day, shortened, lengthened, dropped, or placed when it had been dropped. It also says what skipping it does. Nothing is stored; the dry runs (one per day and one for the skip) run together, each a fraction of a second.
- **A move** (`POST …/move`, the day) stores the session's pin to that day in the week's pins, replacing an earlier move of it. A pin to a day has no window or time (`contracts/planner.yaml`, `Pin`): the planner puts it in the day's first window that keeps it, those not over yet first. Like a draft pin in tri-planner, only a hard rule keeps it off that day; the week then says which in `not_kept`.
- **A skip** (`POST …/skip`) stores tri-planner's "Your call" skip in the week's edits (`WeekEdits.choices`) and takes the session's pin off: the session leaves the week (not dropped, not placed).
- Each asks for the week solve at once. The week's edits and pins belong to the user and the adaptation rules: a solve that was already running stores its answer without overwriting them, and the solve asked for brings the week up to them.

A session on a day that is over stays where it was. Moving a session into another week, and undoing a skip, aren't offered yet.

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
