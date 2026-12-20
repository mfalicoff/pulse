-- Each user's solved weeks (docs/pulse/architecture.md, "The planner contract (internal)"): `pulse-planner` computes a
-- week and stores nothing, so `pulse-api` keeps its answer here, one row per user and week (its Monday, a local date).
-- A solve of the same week again replaces the row; the next solve of the week sends `solution`'s placements back as
-- `previous`, and the next week's sends its `day_after` as `day_before` (src/planner/solve.rs).
--
-- `plans`, `edits` and `pins` are what the week was solved with that `pulse-api` chose (the active plans' weeks, the
-- week's edits and the user's pins), as the planner contract's JSON; `solution` is the planner's whole answer
-- (`SolveWeekResponse`): the placements with their workouts, and the explanation (the dropped sessions and why, the
-- fixed events, the trade-offs, the decisions to ask and the pins not kept). `solved_today` and `solved_now` are the
-- user's local date and `HH:MM` the week was solved at.
CREATE TABLE solved_weeks (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    week_start TEXT NOT NULL,
    plans TEXT NOT NULL,
    edits TEXT,
    pins TEXT NOT NULL,
    solution TEXT NOT NULL,
    solved_today TEXT NOT NULL,
    solved_now TEXT NOT NULL,
    solved_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, week_start)
);
