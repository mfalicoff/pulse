-- Each user's training plans (docs/pulse/plans.md, "Concepts" and "Several plans at once"; src/plans.rs). A user can
-- have several at once, each with a goal type, a sport, its dates and a priority:
--
-- - `sport`: `run`, `bike` or `triathlon` (a triathlon plan covers swimming, cycling and running). At most one plan per
--   sport is active or paused at a time: another one is refused or merged into it.
-- - `goal_type`: `event`, `performance` or `habit`; `goal` is its details as JSON (`PlanGoal` in contracts/openapi.yaml).
-- - `targets`: the goals of plans merged into this one, as JSON (`PlanTarget`s), the secondary targets.
-- - `start_date`, `end_date`: local dates (`YYYY-MM-DD`); no end date for an open-ended plan or a goal reached "as soon
--   as possible".
-- - `priority`: `primary` or `secondary`. While any plan is active, exactly one active plan is primary.
-- - `status`: `active`, `paused` or `ended`; `ended_on` the user's date it ended, `merged_into` the plan it was merged
--   into, if that is how it ended.
-- - `weeks`: the plan's weeks as `pulse-planner`'s `/build-plan` answered them (`PlanWeek`s), null until built;
--   `weeks_stale` (0 or 1) when the planning settings changed since and the weeks from this one on are built again.
CREATE TABLE plans (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    sport TEXT NOT NULL,
    goal_type TEXT NOT NULL,
    goal TEXT NOT NULL,
    targets TEXT NOT NULL,
    start_date TEXT NOT NULL,
    end_date TEXT,
    priority TEXT NOT NULL,
    status TEXT NOT NULL,
    ended_on TEXT,
    merged_into TEXT,
    weeks TEXT,
    weeks_stale BIGINT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE INDEX plans_by_user ON plans (user_id, status);

-- Each user's planning settings, one row per user: tri-planner's `Settings` as JSON (training windows, commute,
-- facilities and their hours, other activities, strength routines, soft-rule choices), less the fields Pulse holds
-- itself (time zone, units, thresholds, the race), which each solve writes over them (src/planner/solve.rs).
-- `time_zone` is the IANA time zone the app last sent with a plan request, the clock the week solves run on. No row:
-- the planner's defaults, no other activities, and UTC.
CREATE TABLE planning_settings (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    settings TEXT NOT NULL,
    time_zone TEXT,
    updated_at BIGINT NOT NULL
);
