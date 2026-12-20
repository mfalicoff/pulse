-- The calculations section of `GET /api/v1/settings` (src/user_settings.rs): the sex the score calculations use
-- (`male` or `female`), NULL when the user never set it. Health-adjacent profile data: never logged, exported.
ALTER TABLE user_settings ADD COLUMN sex_for_calculations TEXT;
