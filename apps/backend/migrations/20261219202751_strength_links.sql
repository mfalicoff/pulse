-- The routine the user picked for a strength session (docs/pulse/data-sources.md, "Strength workouts"; src/strength.rs).
--
-- A session is merged from its recordings when activities are read (src/activities.rs), so a pick is kept against the
-- recording the user picked it for (`source`, `source_id`: the Garmin activity id, the platform's record id or the
-- imported workout's id), and applies to the session that recording is part of. A session whose title is a routine's
-- name links to it without a row here; a pick overrides the title. Picking again replaces the pick. Deleting a routine
-- deletes its picks (src/routines.rs).
CREATE TABLE strength_links (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    source_id TEXT NOT NULL,
    routine_id TEXT NOT NULL REFERENCES routines (id) ON DELETE CASCADE,
    linked_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, source, source_id)
);

CREATE INDEX strength_links_routine ON strength_links (user_id, routine_id);
