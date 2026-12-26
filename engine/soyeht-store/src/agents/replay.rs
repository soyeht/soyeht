//! The replay a harness sends when its session is loaded: read apart, then put in the place of
//! the stored transcript in one change.

use super::{generation_matches, stage_message};
use crate::database::{Change, Error, Result};
use rusqlite::params;
use soyeht_protocol::{ToolStatus, TranscriptMessage, limits};
use std::collections::HashSet;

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
///
/// This runs under the Core lock and a pane's rows reach 32 MiB, so nothing is parsed unless a
/// stored row can hold a cancelled call, and then only the rows that can. Rows are compact JSON,
/// so the text searches below may take a row too many and never one too few.
fn keep_cancelled(change: &Change<'_>, pane: &str) -> Result<()> {
    let status = serde_json::to_string(&ToolStatus::Cancelled)?;
    let status = format!(r#""status":{status}"#);
    let mut calls: HashSet<String> =
        parsed_rows(change, "agent_transcript", pane, &status, |_| true)?
            .into_iter()
            .filter_map(|message| message.tool)
            .filter(|tool| tool.status == ToolStatus::Cancelled)
            .map(|tool| tool.tool_call_id)
            .collect();
    if calls.is_empty() {
        return Ok(());
    }
    for tool in rows_of_calls(change, "agent_transcript", pane, &calls)?
        .into_iter()
        .filter_map(|message| message.tool)
    {
        if matches!(tool.status, ToolStatus::Completed | ToolStatus::Failed) {
            calls.remove(&tool.tool_call_id);
        }
    }
    for mut message in rows_of_calls(change, "agent_replay_transcript", pane, &calls)? {
        let Some(tool) = message.tool.as_mut() else {
            continue;
        };
        if !calls.contains(&tool.tool_call_id) {
            continue;
        }
        tool.status = ToolStatus::Cancelled;
        message.complete = true;
        // The longer word must not push a full message past its limit and lose the replay: it
        // gives up its output, then its content, and if that is not enough stays as replayed.
        if over_limit(&message)?
            && let Some(tool) = message.tool.as_mut()
        {
            tool.raw_output = None;
        }
        if over_limit(&message)?
            && let Some(tool) = message.tool.as_mut()
        {
            tool.content = None;
        }
        if !over_limit(&message)? {
            stage_message(change, pane, &message)?;
        }
    }
    Ok(())
}

fn over_limit(message: &TranscriptMessage) -> Result<bool> {
    Ok(serde_json::to_string(message)?.len() > limits::TRANSCRIPT_MESSAGE_BYTES)
}

/// The pane's rows of `table` that can name one of `calls`.
fn rows_of_calls(
    change: &Change<'_>,
    table: &str,
    pane: &str,
    calls: &HashSet<String>,
) -> Result<Vec<TranscriptMessage>> {
    if calls.is_empty() {
        return Ok(Vec::new());
    }
    let field = r#""toolCallId":"#;
    let named = calls
        .iter()
        .map(|call| Ok(format!("{field}{}", serde_json::to_string(call)?)))
        .collect::<Result<Vec<_>>>()?;
    parsed_rows(change, table, pane, field, |raw| {
        raw.match_indices(field)
            .any(|(at, _)| named.iter().any(|name| raw[at..].starts_with(name)))
    })
}

/// The pane's rows of `table` that hold `text` and pass `wanted`, parsed. SQLite searches for the
/// text, so a row without it is not even copied out.
fn parsed_rows(
    change: &Change<'_>,
    table: &str,
    pane: &str,
    text: &str,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<TranscriptMessage>> {
    let mut statement = change.connection().prepare(&format!(
        "SELECT payload FROM {table} WHERE pane_id=?1 AND instr(payload,?2)>0"
    ))?;
    let mut found = Vec::new();
    for raw in statement.query_map(params![pane, text], |row| row.get::<_, String>(0))? {
        let raw = raw?;
        if wanted(&raw) {
            found.push(serde_json::from_str(&raw)?);
        }
    }
    Ok(found)
}
