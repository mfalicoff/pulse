-- MacroFactor's export and the workout CSV (src/macrofactor.rs; docs/pulse/data-sources.md, "MacroFactor exports").
-- `source` is `macrofactor` (the .xlsx export) or `workouts-csv`. An import replaces, for the local dates it covers,
-- what earlier imports from the same source stored, so rows carry their `local_date` (`YYYY-MM-DD`).
--
-- Daily nutrition from the export's Quick Export sheet, in metric; a field the file didn't send, or sent with a value
-- no person can have, is null.
CREATE TABLE imported_nutrition_days (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    local_date TEXT NOT NULL,
    calories_kcal DOUBLE PRECISION,
    carbohydrate_g DOUBLE PRECISION,
    protein_g DOUBLE PRECISION,
    fat_g DOUBLE PRECISION,
    weight_kg DOUBLE PRECISION,
    expenditure_kcal DOUBLE PRECISION,
    trend_weight_kg DOUBLE PRECISION,
    steps DOUBLE PRECISION,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, source, local_date)
);

-- One strength workout per row. `workout_id` is the local date and the workout's number that day
-- (`2031-05-05#1`). The file has no time of day, so `start_at` is local noon, with the offset then.
CREATE TABLE imported_workouts (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    workout_id TEXT NOT NULL,
    local_date TEXT NOT NULL,
    name TEXT NOT NULL,
    start_at BIGINT NOT NULL,
    utc_offset_min BIGINT NOT NULL,
    duration_s DOUBLE PRECISION NOT NULL,
    imported_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, source, workout_id)
);

-- Each workout's sets in order (`position` from 0), warm-ups included and marked (`warmup` 0 or 1).
CREATE TABLE imported_strength_sets (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    workout_id TEXT NOT NULL,
    position BIGINT NOT NULL,
    local_date TEXT NOT NULL,
    exercise TEXT NOT NULL,
    set_type TEXT,
    warmup BIGINT NOT NULL,
    weight_kg DOUBLE PRECISION,
    reps DOUBLE PRECISION,
    rir DOUBLE PRECISION,
    PRIMARY KEY (user_id, source, workout_id, position)
);

-- Leg sets (fractional when MacroFactor splits a set between muscles) and leg volume per day.
CREATE TABLE imported_leg_days (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    local_date TEXT NOT NULL,
    leg_sets DOUBLE PRECISION NOT NULL,
    leg_volume_kg DOUBLE PRECISION,
    PRIMARY KEY (user_id, source, local_date)
);

-- The user's last import, as Settings shows it: when, in which time zone, the days it covered and what it stored.
CREATE TABLE import_summaries (
    user_id TEXT NOT NULL PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    imported_at BIGINT NOT NULL,
    time_zone TEXT NOT NULL,
    source TEXT NOT NULL,
    first_date TEXT NOT NULL,
    last_date TEXT NOT NULL,
    workouts BIGINT NOT NULL,
    days BIGINT NOT NULL,
    skipped BIGINT NOT NULL
);
