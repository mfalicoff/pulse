-- The program's rotation (docs/pulse/data-sources.md, "Strength workouts"): the routines the user does in turn, in
-- order. `rotation_position` is a routine's place in it, 1 for the first, numbered without gaps; NULL for a routine
-- outside it. The next routine is the one after the latest done, and the "which routine?" suggestions start with it.
ALTER TABLE routines ADD COLUMN rotation_position BIGINT;
