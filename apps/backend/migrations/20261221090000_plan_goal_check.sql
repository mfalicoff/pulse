-- The goal time's realism check `pulse-planner`'s `/build-plan` answered with a plan's weeks (`GoalCheck` in
-- contracts/planner.yaml), as JSON: null until the weeks are built, and for a plan without a goal time. Written with
-- the weeks, so it is as of the thresholds in force when they were last built (src/plans.rs, `set_weeks`).
ALTER TABLE plans ADD COLUMN goal_check TEXT;
