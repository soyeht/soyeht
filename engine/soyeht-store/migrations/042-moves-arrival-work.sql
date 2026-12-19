-- A target's row records where its arrival's work is (`repository`, the folder of the workspace,
-- and `worktree`, the folder the move made), as soon as each is known, so that cancelling the
-- move, or the recovery of one the engine stopped in, removes what was made whatever became of
-- the pane and of the workspace (contract 26, section 8.2).
--
-- These are columns added to `moves` and not part of `041-moves.sql`: that migration shipped with
-- the first slices, and a database that ran it has the table already, so a column written into
-- its `CREATE TABLE IF NOT EXISTS` would never reach it.
ALTER TABLE moves ADD COLUMN repository TEXT;
ALTER TABLE moves ADD COLUMN worktree TEXT;

PRAGMA user_version = 42;
