-- Each routine exercise's reps in reserve (docs/pulse/scoring.md, "Muscle readiness"): what each of its template sets
-- is assumed to end with, 0 to 10. NULL for the model's default (2 reps in reserve).
ALTER TABLE routine_exercises ADD COLUMN rir BIGINT;
