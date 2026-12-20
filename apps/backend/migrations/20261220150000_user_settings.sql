-- Each user's settings, one row per user, one group of columns per section of `GET /api/v1/settings`
-- (src/user_settings.rs). Units first: how values are shown, never how they are stored (always metric). Later sections
-- (cycle tracking, ...) add their own columns, each with a default, so a row saved before them keeps working.
-- No row: the defaults (`Units::default`, metric, weeks from Monday, the 24-hour clock).
CREATE TABLE user_settings (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    distance_unit TEXT NOT NULL,
    weight_unit TEXT NOT NULL,
    temperature_unit TEXT NOT NULL,
    pool_unit TEXT NOT NULL,
    week_start TEXT NOT NULL,
    clock TEXT NOT NULL,
    updated_at BIGINT NOT NULL
);
