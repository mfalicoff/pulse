-- How Pulse worked out a suggested threshold (docs/pulse/scoring.md, "Zones", Derived thresholds): `highest_seen`
-- (max HR, the highest heart rate seen in the kind's sport) or `sleep_average` (resting HR, the average of the recent
-- nights). NULL for a suggestion from Garmin, a test, a race or a workout's best. Accepting the suggestion carries it
-- onto the threshold.
ALTER TABLE zone_suggestions ADD COLUMN derived TEXT;
