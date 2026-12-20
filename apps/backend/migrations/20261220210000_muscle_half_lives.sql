-- Each user's learned muscle half-lives (src/muscle_calibration.rs, docs/pulse/scoring.md "Muscle readiness",
-- Calibration): one row per user and muscle whose half-life a soreness check-in has raised. `factor` multiplies the
-- muscle's default half-life (1.1 after one raise, never above 1.5); `raised_on` is the local date (`YYYY-MM-DD`) of
-- the check-in that last raised it, so the same check-in never raises it twice and raises are a week apart.
-- No row: the default half-life.
CREATE TABLE muscle_half_lives (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    muscle TEXT NOT NULL,
    factor DOUBLE PRECISION NOT NULL,
    raised_on TEXT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, muscle)
);
