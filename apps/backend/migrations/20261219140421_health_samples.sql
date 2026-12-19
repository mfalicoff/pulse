-- Samples the app uploads from the phone's health store (POST /api/v1/health/samples; docs/pulse/data-sources.md,
-- "Health Connect and HealthKit"): food, weight, body fat, workouts, the menstrual cycle, steps and sleep.
--
-- One row per platform record: `record_id` is the platform's id, unique per `source` (health_connect, healthkit), so a
-- re-sent record replaces its row instead of adding one, and a deleted record deletes it. `data` is the kind's values
-- as JSON (src/health_samples.rs). `local_date` is `start_at` at `utc_offset_min`, kept so a time-zone change never
-- moves history.
--
-- `time_unknown` is 1 for a food entry stamped with a bulk sync time rather than when it was logged: it is left out of
-- the meal timing rules.
CREATE TABLE health_samples (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    record_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    start_at BIGINT NOT NULL,
    end_at BIGINT,
    utc_offset_min BIGINT NOT NULL,
    local_date TEXT NOT NULL,
    origin TEXT,
    data TEXT NOT NULL,
    time_unknown BIGINT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, source, record_id)
);

CREATE INDEX health_samples_user_kind_date ON health_samples (user_id, kind, local_date);
CREATE INDEX health_samples_user_kind_start ON health_samples (user_id, kind, start_at);
