-- What each user's workouts sent to the watch through intervals.icu are (src/send_workouts.rs), one row per watch
-- workout: a placed session's, or one part of a brick or of a session on the commute. `workout_key` is
-- `<week_start>/<session_id>[/<part>]`. `event_id` is intervals.icu's event (null when it was never sent) and
-- `fingerprint` the hash of the event as last sent, so an unchanged workout isn't sent again. `error` is why the last
-- send or update failed, worded for the user and carrying no value; `sent_at`, `updated_at` and `failed_at` are
-- instants (Unix milliseconds, UTC).
CREATE TABLE watch_workouts (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    workout_key TEXT NOT NULL,
    week_start TEXT NOT NULL,
    session_id TEXT NOT NULL,
    part TEXT NOT NULL,
    day TEXT NOT NULL,
    event_id TEXT,
    fingerprint TEXT,
    sent_at BIGINT,
    updated_at BIGINT,
    error TEXT,
    failed_at BIGINT,
    PRIMARY KEY (user_id, workout_key)
);

-- The last daily send's summary for each user, as Settings shows it: when (`sent_at`), how many workouts the 7 days
-- from `first_day` to `last_day` hold and how many intervals.icu holds as planned, and the first failure's message.
CREATE TABLE watch_sends (
    user_id TEXT PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    sent_at BIGINT NOT NULL,
    workouts BIGINT NOT NULL,
    sent BIGINT NOT NULL,
    error TEXT,
    first_day TEXT NOT NULL,
    last_day TEXT NOT NULL
);
