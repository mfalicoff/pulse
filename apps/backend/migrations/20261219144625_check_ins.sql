-- The morning check-in (PUT /api/v1/check-ins/{date}; docs/pulse/scoring.md, "Recovery" and "Menstrual cycle"): one
-- per user per local date, replaced when the user saves it again.
--
-- `soreness` is JSON, a level per body region the user answered (src/check_ins.rs). `energy` (1 to 5) and
-- `alcohol_drinks` are null when not answered; `ill` is 0 or 1. `cycle` is JSON (period flow and symptoms), null
-- unless the user tracks their cycle: kept in its own column so cycle data can be deleted on its own.
-- `utc_offset_min` is the user's offset when they checked in, so a time-zone change never moves history.
CREATE TABLE check_ins (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    local_date TEXT NOT NULL,
    utc_offset_min BIGINT NOT NULL,
    soreness TEXT NOT NULL,
    energy BIGINT,
    alcohol_drinks BIGINT,
    ill BIGINT NOT NULL,
    cycle TEXT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, local_date)
);
