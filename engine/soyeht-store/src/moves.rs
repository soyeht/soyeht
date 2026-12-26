//! The moves this engine holds (contract 26, section 8.2): one row per `moveId`, so a restart
//! changes nothing. The source's row is also what keeps a pane fenced, and `commit_seq` is
//! assigned here, in the transaction that commits the move.
use crate::database::{Change, Error, Result, Store};
use rusqlite::{Row, params};
use serde::{Serialize, de::DeserializeOwned};
use soyeht_protocol::{MoveManifest, MovePeer, MoveSide, MoveState};

/// One move, as the engine keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveRow {
    pub move_id: String,
    pub side: MoveSide,
    pub state: MoveState,
    pub pane_id: Option<String>,
    pub workspace_id: Option<String>,
    /// The other machine as the carrier said it: a claim, never a decision.
    pub peer: MovePeer,
    pub reason: Option<String>,
    pub branch: Option<String>,
    /// On the target, the folder of the workspace the arrival's worktree belongs to, once it chose
    /// one. On the source, the folder the move captured.
    pub repository: Option<String>,
    /// The worktree the target made for the arrival, once it exists.
    pub worktree: Option<String>,
    pub head: Option<String>,
    /// The manifest the source made at `prepared`, as it sent it.
    pub manifest: Option<MoveManifest>,
    pub commit_seq: Option<u64>,
    /// The engine's own clock when it wrote `committed`, in Unix seconds.
    pub committed_unix: Option<i64>,
    pub created_unix: i64,
    pub updated_unix: i64,
}

impl MoveRow {
    /// Whether nothing more happens to the move: its fence is lifted or its staging is gone.
    pub fn is_final(&self) -> bool {
        is_final(&self.state)
    }
}

/// Whether `state` ends a move on either side.
pub fn is_final(state: &MoveState) -> bool {
    matches!(
        state,
        MoveState::Released | MoveState::Cancelled | MoveState::Started
    )
}

fn text<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(text) => Ok(text),
        _ => Err(Error::InvalidMove),
    }
}

fn parse<T: DeserializeOwned>(text: String) -> Result<T> {
    serde_json::from_value(serde_json::Value::String(text)).map_err(|_| Error::InvalidMove)
}

const COLUMNS: &str = "move_id,side,state,pane_id,workspace_id,peer_engine_id,peer_name,reason,\
    branch,repository,worktree,head,manifest,commit_seq,committed_unix,created_unix,updated_unix";

fn read(row: &Row<'_>) -> rusqlite::Result<Result<MoveRow>> {
    let manifest: Option<String> = row.get(12)?;
    let commit_seq: Option<i64> = row.get(13)?;
    let side: String = row.get(1)?;
    let state: String = row.get(2)?;
    let (move_id, pane_id, workspace_id) = (row.get(0)?, row.get(3)?, row.get(4)?);
    let peer = MovePeer {
        engine_id: row.get(5)?,
        name: row.get(6)?,
    };
    let (reason, branch, head) = (row.get(7)?, row.get(8)?, row.get(11)?);
    let (repository, worktree) = (row.get(9)?, row.get(10)?);
    let (committed_unix, created_unix, updated_unix) = (row.get(14)?, row.get(15)?, row.get(16)?);
    Ok((|| {
        Ok(MoveRow {
            move_id,
            side: parse(side)?,
            state: parse(state)?,
            pane_id,
            workspace_id,
            peer,
            reason,
            branch,
            repository,
            worktree,
            head,
            manifest: manifest
                .map(|json| serde_json::from_str(&json))
                .transpose()?,
            commit_seq: commit_seq
                .map(|seq| u64::try_from(seq).map_err(|_| Error::InvalidMove))
                .transpose()?,
            committed_unix,
            created_unix,
            updated_unix,
        })
    })())
}

fn rows(store: &Store, filter: &str, arguments: &[&dyn rusqlite::ToSql]) -> Result<Vec<MoveRow>> {
    let mut statement = store
        .connection()
        .prepare(&format!("SELECT {COLUMNS} FROM moves {filter}"))?;
    statement
        .query_map(arguments, read)?
        .map(|row| row.map_err(Error::from).and_then(|inner| inner))
        .collect()
}

/// The move `move_id`, if this engine holds it.
pub fn get(store: &Store, move_id: &str) -> Result<Option<MoveRow>> {
    Ok(rows(store, "WHERE move_id=?1", &[&move_id])?
        .into_iter()
        .next())
}

/// Every move that is not final, oldest first.
pub fn open(store: &Store) -> Result<Vec<MoveRow>> {
    // The states are filtered by the database, so a snapshot does not read and parse the manifest
    // of every move this engine ever made. They are the states `is_final` names.
    rows(
        store,
        "WHERE state NOT IN ('released','cancelled','started') ORDER BY created_unix,move_id",
        &[],
    )
}

/// What the end of a move's references needs of its row, without the manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub move_id: String,
    pub side: MoveSide,
    pub state: MoveState,
    pub repository: Option<String>,
    pub workspace_id: Option<String>,
    pub updated_unix: i64,
}

/// The key, before the move's id, under which `metadata` says that the references of a move are
/// gone: its value is when the move's row had last been written then.
const REFERENCES_REMOVED: &str = "move-references-removed:";

/// The moves whose row was last written before `unix`, without those whose references were
/// removed since that write.
pub fn references_due(store: &Store, unix: i64) -> Result<Vec<Written>> {
    let mut statement = store.connection().prepare(
        "SELECT move_id,side,state,repository,workspace_id,updated_unix FROM moves \
         WHERE updated_unix<?1 AND NOT EXISTS(SELECT 1 FROM metadata \
         WHERE key=?2||moves.move_id AND value=CAST(moves.updated_unix AS TEXT))",
    )?;
    let found = statement
        .query_map(params![unix, REFERENCES_REMOVED], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    found
        .into_iter()
        .map(
            |(move_id, side, state, repository, workspace_id, updated_unix)| {
                Ok(Written {
                    move_id,
                    side: parse(side)?,
                    state: parse(state)?,
                    repository,
                    workspace_id,
                    updated_unix,
                })
            },
        )
        .collect()
}

/// Records that the references of each of `moves` are gone, as of the write of its row given with
/// it.
pub fn references_removed(store: &Store, moves: &[(String, i64)]) -> Result<()> {
    let change = store.connection().unchecked_transaction()?;
    for (move_id, written) in moves {
        change.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES (?1||?2,CAST(?3 AS TEXT))",
            params![REFERENCES_REMOVED, move_id, written],
        )?;
    }
    change.commit()?;
    Ok(())
}

/// The moves of `branch` this engine sent to `engine_id` and that committed, which is how it
/// knows a session comes back to where it was.
pub fn sent_to(store: &Store, engine_id: &str, branch: &str) -> Result<Vec<MoveRow>> {
    rows(
        store,
        "WHERE side='source' AND commit_seq IS NOT NULL AND peer_engine_id=?1 AND branch=?2 \
         ORDER BY created_unix,move_id",
        &[&engine_id, &branch],
    )
}

/// Writes the move, creating it or replacing what the row held.
pub fn save(change: &Change<'_>, row: &MoveRow) -> Result<()> {
    let manifest = row
        .manifest
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let commit_seq = row
        .commit_seq
        .map(|seq| i64::try_from(seq).map_err(|_| Error::InvalidMove))
        .transpose()?;
    change.connection().execute(
        &format!(
            "INSERT INTO moves({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
             ON CONFLICT(move_id) DO UPDATE SET state=excluded.state,pane_id=excluded.pane_id,
               workspace_id=excluded.workspace_id,reason=excluded.reason,branch=excluded.branch,
               repository=excluded.repository,worktree=excluded.worktree,head=excluded.head,manifest=excluded.manifest,commit_seq=excluded.commit_seq,
               committed_unix=excluded.committed_unix,updated_unix=excluded.updated_unix"
        ),
        params![
            row.move_id,
            text(&row.side)?,
            text(&row.state)?,
            row.pane_id,
            row.workspace_id,
            row.peer.engine_id,
            row.peer.name,
            row.reason,
            row.branch,
            row.repository,
            row.worktree,
            row.head,
            manifest,
            commit_seq,
            row.committed_unix,
            row.created_unix,
            row.updated_unix,
        ],
    )?;
    Ok(())
}

/// The next `commitSeq`: one more than the largest this engine ever wrote, so a start on the
/// target can tell that the source committed after the fence (contract 26, section 8.1). The
/// engine is the store's only writer and writes under the Core lock, so no other commit takes the
/// number between this read and the write; a unique index refuses a repeat all the same.
pub fn next_commit_seq(store: &Store) -> Result<u64> {
    let last: i64 = store.connection().query_row(
        "SELECT COALESCE(MAX(commit_seq),0) FROM moves",
        [],
        |row| row.get(0),
    )?;
    u64::try_from(last)
        .map_err(|_| Error::InvalidMove)
        .map(|last| last + 1)
}
