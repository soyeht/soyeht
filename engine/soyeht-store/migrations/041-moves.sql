-- Moving a live agent session to another computer (contract 26, section 8.2): one row per
-- `moveId` this engine holds, so a restart changes nothing. The row says which pane the move
-- holds and in which state, and the pane is fenced while a source's move is open: the recovery
-- of an agent never resumes it (section 8.1). `manifest` is the JSON the source made at
-- `prepared`, kept as it was sent; `commit_seq` is the engine's own counter, written in the
-- transaction that commits the move, and `committed_unix` the engine's clock then, which the
-- forced release of section 8.3 judges by. A target's row also records where its arrival's work
-- is (`repository`, the folder of the workspace, and `worktree`, the folder the move made), as
-- soon as each is known, so that cancelling the move, or the recovery of one the engine stopped
-- in, removes what was made whatever became of the pane and of the workspace (section 8.2).
CREATE TABLE IF NOT EXISTS moves (
  move_id TEXT PRIMARY KEY CHECK(length(move_id) BETWEEN 1 AND 128),
  side TEXT NOT NULL CHECK(side IN ('source','target')),
  state TEXT NOT NULL,
  pane_id TEXT,
  workspace_id TEXT,
  peer_engine_id TEXT NOT NULL,
  peer_name TEXT NOT NULL,
  reason TEXT,
  branch TEXT,
  repository TEXT,
  worktree TEXT,
  head TEXT,
  manifest TEXT,
  commit_seq INTEGER CHECK(commit_seq IS NULL OR commit_seq > 0),
  committed_unix INTEGER,
  created_unix INTEGER NOT NULL,
  updated_unix INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS moves_pane ON moves(pane_id);
CREATE UNIQUE INDEX IF NOT EXISTS moves_commit_seq ON moves(commit_seq) WHERE commit_seq IS NOT NULL;

PRAGMA user_version = 41;
