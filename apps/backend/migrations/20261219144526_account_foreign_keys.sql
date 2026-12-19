-- Foreign keys from `activity_fit_files` and `user_secrets` to `users`, which those tables were created without. The
-- account delete (src/account_data.rs) removes every row of a user itself; the keys make the database refuse a row for
-- a user that doesn't exist, such as one a job writes while that user's account is being deleted.
--
-- SQLite can't add a constraint to a table, so each table is built again under a new name, its rows copied, and the
-- old one dropped. A row whose user doesn't exist is dropped with it: it belonged to nobody.

CREATE TABLE activity_fit_files_v2 (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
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
INSERT INTO activity_fit_files_v2
    (user_id, activity_id, file_path, file_size, parser_version, start_at, utc_offset_s, local_date, sport, parsed,
     created_at, updated_at)
SELECT user_id, activity_id, file_path, file_size, parser_version, start_at, utc_offset_s, local_date, sport, parsed,
       created_at, updated_at
FROM activity_fit_files
WHERE user_id IN (SELECT id FROM users);
DROP TABLE activity_fit_files;
ALTER TABLE activity_fit_files_v2 RENAME TO activity_fit_files;
CREATE INDEX activity_fit_files_parser_version ON activity_fit_files (parser_version);

CREATE TABLE user_secrets_v2 (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    ciphertext TEXT NOT NULL,
    last4 TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, kind)
);
INSERT INTO user_secrets_v2 (user_id, kind, ciphertext, last4, created_at, updated_at)
SELECT user_id, kind, ciphertext, last4, created_at, updated_at
FROM user_secrets
WHERE user_id IN (SELECT id FROM users);
DROP TABLE user_secrets;
ALTER TABLE user_secrets_v2 RENAME TO user_secrets;
