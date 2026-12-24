//! The replay a harness sends when its session is loaded: read apart, then put in the place of
//! the stored transcript in one change.

use super::generation_matches;
use crate::database::{Change, Error, Result};
use rusqlite::params;

pub fn discard_replay(change: &Change<'_>, pane: &str) -> Result<()> {
    let tx = change.connection();
    tx.execute(
        "DELETE FROM agent_replay_transcript WHERE pane_id=?1",
        [pane],
    )?;
    Ok(())
}

/// Drops a pane's whole conversation, with any replay being read (contract 19, section 6.1).
pub fn clear_transcript(change: &Change<'_>, pane: &str) -> Result<()> {
    discard_replay(change, pane)?;
    change
        .connection()
        .execute("DELETE FROM agent_transcript WHERE pane_id=?1", [pane])?;
    Ok(())
}

pub fn publish_replay(change: &Change<'_>, pane: &str, generation: u32) -> Result<()> {
    let tx = change.connection();
    generation_matches(tx, pane, generation)?;
    let stale: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_replay_transcript WHERE pane_id=?1 AND generation<>?2)",
        params![pane, generation],
        |r| r.get(0),
    )?;
    if stale {
        return Err(Error::StaleTranscriptReplay);
    }
    tx.execute("DELETE FROM agent_transcript WHERE pane_id=?1", [pane])?;
    tx.execute(
        "INSERT INTO agent_transcript SELECT * FROM agent_replay_transcript WHERE pane_id=?1",
        [pane],
    )?;
    tx.execute(
        "DELETE FROM agent_replay_transcript WHERE pane_id=?1",
        [pane],
    )?;
    Ok(())
}
