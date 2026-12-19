-- The shared job scheduler (src/jobs/; docs/pulse/architecture.md, "Multi-user"): the syncs, the score refresh, the
-- sends and the notifications run per user, staggered, with one lock per user.
--
-- Nothing here is health data. A failed run keeps a stable error code (`key_expired`), never an error's text.

-- One row per user and job kind: when it runs next, and how its last run went.
CREATE TABLE user_jobs (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    next_run_at BIGINT NOT NULL,
    last_started_at BIGINT,
    last_finished_at BIGINT,
    -- ok, skipped (nothing to do, such as no Garmin connected) or failed; NULL before the first run.
    last_status TEXT,
    -- A snake_case code when the last run failed, NULL otherwise.
    last_error TEXT,
    last_success_at BIGINT,
    -- The first of the failures in a row; NULL once a run succeeds or skips.
    failing_since BIGINT,
    PRIMARY KEY (user_id, kind)
);
CREATE INDEX user_jobs_due ON user_jobs (kind, next_run_at);

-- The per-user lock: while a user's row here has `locked_until` in the future, none of that user's other jobs start.
-- It is a lease, so a run that dies frees its user when the lease ends.
CREATE TABLE user_job_locks (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Which scheduler took it (a UUID per process and run), so only that run releases it.
    holder TEXT NOT NULL,
    kind TEXT NOT NULL,
    locked_until BIGINT NOT NULL
);
