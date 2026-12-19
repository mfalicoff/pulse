-- Routines and the exercises Pulse doesn't know (docs/pulse/data-sources.md, "Strength workouts"; docs/pulse/scoring.md,
-- "Muscle readiness").
--
-- The exercise catalogue itself is code (src/exercises/catalogue.rs), shared by every user. `custom_exercises` holds
-- each user's own mappings: an exercise the catalogue doesn't know, mapped once by the user, either as the same as a
-- catalogue exercise (`same_as`, a catalogue id) or with its own muscles (`muscles`, JSON: [{"muscle", "role"}]) and
-- `modifier`. `name_key` is the name as it is matched (src/exercises.rs, `exercise_key`): one per user, so a routine
-- exercise of that name finds it.
CREATE TABLE custom_exercises (
    id TEXT NOT NULL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    same_as TEXT,
    modifier TEXT NOT NULL,
    muscles TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    UNIQUE (user_id, name_key)
);

-- A routine: a name and its exercises with template sets and reps, copied once from the user's MacroFactor program.
-- `name_key` (the name lower-cased, spaces collapsed) is unique per user, so a session titled with a routine's name
-- links to exactly one. `usual_minutes` is how long the routine usually takes, which scales its template sets by the
-- session's real length.
CREATE TABLE routines (
    id TEXT NOT NULL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    usual_minutes BIGINT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    UNIQUE (user_id, name_key)
);

-- A routine's exercises in order. `name` is the exercise as the user's program names it; `exercise_id` is the catalogue
-- or custom exercise the user picked for it, if any. Without one, the name is matched (src/exercises.rs, `Resolver`);
-- a name nothing matches is an unmapped exercise, listed by GET /api/v1/exercises/unmapped.
CREATE TABLE routine_exercises (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    routine_id TEXT NOT NULL REFERENCES routines (id) ON DELETE CASCADE,
    position BIGINT NOT NULL,
    name TEXT NOT NULL,
    exercise_id TEXT,
    sets BIGINT NOT NULL,
    reps_min BIGINT NOT NULL,
    reps_max BIGINT NOT NULL,
    PRIMARY KEY (routine_id, position)
);

CREATE INDEX routine_exercises_user ON routine_exercises (user_id, routine_id);
