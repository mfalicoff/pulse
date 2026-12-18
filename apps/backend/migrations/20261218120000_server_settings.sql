-- Server-wide settings, one value per key. Not user data: nothing here belongs to a user, so there is no user_id.
CREATE TABLE server_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at BIGINT NOT NULL
);
