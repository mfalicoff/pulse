-- Training zones (docs/pulse/scoring.md, "Zones"; src/zones.rs): per user and per kind (heart rate for running,
-- cycling and other sports, run pace, power, swim pace), versioned by date so past workouts keep the zones they were
-- recorded with.
--
-- A row of `zone_versions` is one kind's set-up in effect from `effective_from` (a local date, `YYYY-MM-DD`) until the
-- kind's next version. Saving a kind again on the same date replaces that day's version. `method` is how the zones are
-- worked out (`lthr`, `heart_rate_reserve`, `max_hr`, `garmin`, `custom`, `threshold_pace`, `coggan`, `css`);
-- `thresholds` is JSON, each threshold the kind keeps with its value, source and the date it was measured;
-- `bounds` is JSON, where zones 2 to 5 start, for Garmin's or custom heart rate zones only.
CREATE TABLE zone_versions (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    effective_from TEXT NOT NULL,
    method TEXT NOT NULL,
    thresholds TEXT NOT NULL,
    bounds TEXT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, kind, effective_from)
);

-- A new threshold implied by Garmin, a test, a race or a workout, which changes the zones only once the user accepts
-- it. At most one pending suggestion per user, kind and threshold: a newer one replaces it. `status` is `pending`,
-- `accepted` or `dismissed`; `decided_at` is when the user accepted or dismissed it. `basis` is JSON, the numbers the
-- suggestion rests on (a 5-minute best, a 20-minute best, the days looked at), for the app to explain it.
CREATE TABLE zone_suggestions (
    id TEXT NOT NULL PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    threshold TEXT NOT NULL,
    value BIGINT NOT NULL,
    source TEXT NOT NULL,
    detected_on TEXT NOT NULL,
    basis TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    decided_at BIGINT
);

CREATE INDEX zone_suggestions_by_user ON zone_suggestions (user_id, status);

-- The user's zone preferences: whether a new max HR, LTHR or FTP the watch detects is suggested (1) or ignored (0).
-- No row means the default, suggested.
CREATE TABLE zone_preferences (
    user_id TEXT NOT NULL PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    update_from_garmin BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
