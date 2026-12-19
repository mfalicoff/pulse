-- The Garmin sync (src/garmin/sync.rs; docs/pulse/data-sources.md, "Garmin"): each user's activities and daily metrics
-- from the Garmin Personal API, and where their next sync starts. The activities' FIT files are in
-- `activity_fit_files` (as `garmin:<garmin_id>`), their raw files under the user's files folder.

-- One row per Garmin activity: every activity is stored once per Garmin id, and a later sync updates it.
CREATE TABLE garmin_activities (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    garmin_id BIGINT NOT NULL,
    -- Garmin's activity type key (`running`, `lap_swimming`) and the sport Pulse reads it as (swim, bike, run,
    -- strength, other).
    type_key TEXT NOT NULL,
    sport TEXT NOT NULL,
    name TEXT,
    -- The start, Unix milliseconds UTC, with the watch's UTC offset and local date. Without an offset (neither the
    -- activity list nor the FIT file gives one) the local date is the UTC date. When Garmin sends only the watch's
    -- local time and there is no FIT file, `start_at` is that local time read as UTC, with no offset.
    start_at BIGINT NOT NULL,
    utc_offset_min BIGINT,
    local_date TEXT NOT NULL,
    duration_s DOUBLE PRECISION NOT NULL,
    distance_m DOUBLE PRECISION,
    avg_hr DOUBLE PRECISION,
    max_hr DOUBLE PRECISION,
    avg_power DOUBLE PRECISION,
    max_power DOUBLE PRECISION,
    calories DOUBLE PRECISION,
    -- What became of its FIT file: `stored` (in activity_fit_files), `none` (Garmin has none: an activity entered by
    -- hand) or `unreadable` (the file didn't parse). Each is settled once; a later sync doesn't download it again.
    fit_file TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, garmin_id)
);
CREATE INDEX garmin_activities_day ON garmin_activities (user_id, local_date);

-- One row per day Garmin had a metric for, by Garmin's calendar date. A metric the watch doesn't record stays NULL; a
-- later sync fills a NULL and replaces a value, never clears one.
CREATE TABLE garmin_days (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    local_date TEXT NOT NULL,
    hrv_ms DOUBLE PRECISION,
    sleep_seconds BIGINT,
    sleep_score BIGINT,
    sleep_deep_seconds BIGINT,
    sleep_light_seconds BIGINT,
    sleep_rem_seconds BIGINT,
    sleep_awake_seconds BIGINT,
    resting_hr BIGINT,
    body_battery_high BIGINT,
    body_battery_low BIGINT,
    stress_avg BIGINT,
    steps BIGINT,
    spo2_avg DOUBLE PRECISION,
    vo2max_run DOUBLE PRECISION,
    vo2max_bike DOUBLE PRECISION,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, local_date)
);

-- Each user's sync progress and their key's expiry. No health data.
CREATE TABLE garmin_sync (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The first date a sync asked Garmin for (`YYYY-MM-DD`): the start of the user's Garmin history in Pulse.
    history_from TEXT,
    -- The last date the latest finished sync reached. The next one starts 2 days before it.
    synced_through TEXT,
    last_synced_at BIGINT,
    -- When the saved key expires (Unix milliseconds), read from the key itself; NULL when it doesn't say, or when no
    -- key is saved.
    key_expires_at BIGINT,
    updated_at BIGINT NOT NULL
);
