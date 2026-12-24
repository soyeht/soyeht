//! The replay a harness sends when its session is loaded: read apart, then put in the place of
//! the stored transcript in one change.

use super::{generation_matches, stage_message};
use crate::database::{Change, Error, Result};
use rusqlite::params;
use soyeht_protocol::{ToolStatus, TranscriptMessage, limits};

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
    keep_cancelled(change, pane)?;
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

/// A call the person cancelled stays cancelled: the replay is the harness's own record, where a
/// command it interrupted is often completed. Calls are matched by tool call id. An id that the
/// stored transcript also holds as completed or failed names more than one call, and keeps what
/// the replay says.
fn keep_cancelled(change: &Change<'_>, pane: &str) -> Result<()> {
    let mut statement = change.connection().prepare(
        "SELECT payload FROM agent_replay_transcript
         WHERE pane_id=?1 AND json_extract(payload,'$.tool.toolCallId') IN (
             SELECT json_extract(payload,'$.tool.toolCallId') AS call FROM agent_transcript
             WHERE pane_id=?1 AND call IS NOT NULL
             GROUP BY call
             HAVING SUM(json_extract(payload,'$.tool.status')='cancelled')>0
                AND SUM(json_extract(payload,'$.tool.status') IN ('completed','failed'))=0)",
    )?;
    let replayed = statement
        .query_map([pane], |row| row.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for raw in replayed {
        let mut message: TranscriptMessage = serde_json::from_str(&raw)?;
        if let Some(tool) = message.tool.as_mut() {
            tool.status = ToolStatus::Cancelled;
        }
        message.complete = true;
        // The longer word must not push a full message past its limit and lose the replay.
        if serde_json::to_string(&message)?.len() > limits::TRANSCRIPT_MESSAGE_BYTES
            && let Some(tool) = message.tool.as_mut()
        {
            tool.content = None;
            tool.raw_output = None;
        }
        stage_message(change, pane, &message)?;
    }
    Ok(())
}
