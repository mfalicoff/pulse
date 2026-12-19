-- The night's sleep window and the day's naps from Garmin's sleep summary, for the sleep score (docs/pulse/scoring.md,
-- "Sleep"): when sleep began and ended (Unix milliseconds, UTC, awake time included), the watch's UTC offset that night
-- in minutes, and the naps on the calendar date in seconds. NULL where Garmin didn't send them, as every metric.

ALTER TABLE garmin_days ADD COLUMN sleep_start_at BIGINT;
ALTER TABLE garmin_days ADD COLUMN sleep_end_at BIGINT;
ALTER TABLE garmin_days ADD COLUMN sleep_utc_offset_min BIGINT;
ALTER TABLE garmin_days ADD COLUMN nap_seconds BIGINT;
