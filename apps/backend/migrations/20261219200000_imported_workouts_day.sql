-- Merged activities (src/activities.rs) read imported workouts by local date, as they read Garmin's.
CREATE INDEX imported_workouts_day ON imported_workouts (user_id, local_date);
