-- The night's detail from Garmin's per-night sleep data, for the Sleep screen (docs/pulse/scoring.md, "Sleep"): the
-- stage timeline as JSON (`[{"stage": "deep", "start_at": <ms>, "end_at": <ms>}, ...]`, stages `deep`, `light`, `rem`
-- or `awake`, Unix milliseconds UTC), the lowest heart rate during sleep and when it was, the night's average breathing
-- rate in breaths a minute, and how many times the night was woken. NULL where Garmin didn't send them, as every metric.

ALTER TABLE garmin_days ADD COLUMN sleep_stages TEXT;
ALTER TABLE garmin_days ADD COLUMN sleep_lowest_hr BIGINT;
ALTER TABLE garmin_days ADD COLUMN sleep_lowest_hr_at BIGINT;
ALTER TABLE garmin_days ADD COLUMN sleep_respiration_avg DOUBLE PRECISION;
ALTER TABLE garmin_days ADD COLUMN sleep_awake_count BIGINT;
