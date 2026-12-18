-- Each activity's FIT file, parsed (src/fit.rs). The raw file is on disk under the files folder
-- (<PULSE_FILES_DIR>/<user_id>/fit/…), at `file_path` relative to that folder; `parsed` is the parser's JSON output for
-- it, at `parser_version`, so a newer parser can find the rows to parse again from the raw file.
--
-- `activity_id` is the activity's id within the user's data (the Garmin activity id for a Garmin download). One FIT
-- file per activity: storing a new one replaces the old.
CREATE TABLE activity_fit_files (
    user_id TEXT NOT NULL,
    activity_id TEXT NOT NULL,
    file_path TEXT NOT NULL,
    file_size BIGINT NOT NULL,
    parser_version BIGINT NOT NULL,
    start_at BIGINT NOT NULL,
    utc_offset_s BIGINT,
    local_date TEXT,
    sport TEXT,
    parsed TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, activity_id)
);

CREATE INDEX activity_fit_files_parser_version ON activity_fit_files (parser_version);
