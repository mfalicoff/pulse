-- Notifications (docs/pulse/notifications.md, "Decision (2026-12-18): local notifications for now"): the server's
-- events wait here until each of the user's phones fetches them and raises them itself. There is no push service.
--
-- `notifications` holds one row per event. `event_key` names the event (`garmin_key_expiring:<expiry>`) and is unique
-- per user, so the same event is never raised twice. `kind` is the setting that turns it off (`which_routine`,
-- `morning_recovery`, `garmin`). `title` and `body` are the text the phone shows: never a health value, a key, an email
-- or cycle data. `target` is the app route a tap opens. `opened_at` is set when the user opens it on any phone.
CREATE TABLE notifications (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    event_key TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    target TEXT,
    created_at BIGINT NOT NULL,
    opened_at BIGINT,
    UNIQUE (user_id, event_key)
);
CREATE INDEX notifications_user_created ON notifications (user_id, created_at);

-- Which device has shown which notification: a phone fetches only the ones it hasn't shown yet, so it never shows one
-- twice. Revoking the device deletes its rows.
CREATE TABLE notification_deliveries (
    notification_id TEXT NOT NULL REFERENCES notifications (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    device_id TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    delivered_at BIGINT NOT NULL,
    PRIMARY KEY (notification_id, device_id)
);
CREATE INDEX notification_deliveries_user_device ON notification_deliveries (user_id, device_id);

-- Each user's notification settings: each type on (1) or off (0), the check-in reminder's time and the quiet hours,
-- times as `HH:MM` in the user's local time. No row: the defaults (src/notifications.rs, `Settings::default`).
CREATE TABLE notification_settings (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    which_routine BIGINT NOT NULL,
    morning_recovery BIGINT NOT NULL,
    check_in_reminder BIGINT NOT NULL,
    check_in_time TEXT NOT NULL,
    garmin BIGINT NOT NULL,
    quiet_hours BIGINT NOT NULL,
    quiet_from TEXT NOT NULL,
    quiet_to TEXT NOT NULL,
    updated_at BIGINT NOT NULL
);
