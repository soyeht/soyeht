//! `agent.report_problem`: an agent tells the person that its task or its environment looks
//! broken, with no task needed. The kind goes to the engine log; the words go to the person as an
//! attention item of the pane's workspace, which no agent reads and nothing answers during the run.

use crate::{
    core::Core,
    errors::{self, Result},
    model, text_reduction,
};
use serde_json::{Value, json};
use soyeht_platform::log;
use soyeht_protocol::{AgentReportProblemParams, AttentionItem, limits};
use soyeht_store::agents;

const CUT: &str = "... [truncated]";
/// What the agent is told: the report reached the person, and nobody replies during the run.
const RECORDED: &str =
    "Recorded for the person. Nobody answers during this run: go on with what you can.";

/// Records a problem the agent bound to `connection` reports, as the person's attention item.
/// A pane has one such item, which its next report replaces, and at most as many reports in a
/// window as it may send messages, so a loop of reports cannot push the person's other items
/// out of the inbox.
pub(crate) fn report(core: &mut Core, connection: &str, raw: &Value) -> Result<Value> {
    let params: AgentReportProblemParams = serde_json::from_value(raw.clone())
        .map_err(|_| errors::invalid("Invalid problem report"))?;
    let sender = core.agent_sender(connection)?;
    let words = text_reduction::reduce(&params.text);
    if words.trim().is_empty() {
        return Err(errors::invalid("A problem report needs words"));
    }
    let pane = sender.pane_id.clone();
    let now_ms = core.now_ms();
    let since_ms = now_ms - (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000;
    // The rate of reports is the rate of messages a pane sends to itself, which no pane sends.
    let times =
        agents::message_times(&core.store, &pane, &pane, since_ms).map_err(errors::storage)?;
    if let Some(retry_after_sec) = super::methods::message_retry_after(&times, now_ms) {
        return Err(errors::rate_limited(
            "This pane has reported too many problems; the person has them",
            retry_after_sec,
        ));
    }
    let kind = errors::wire_name(&params.kind);
    let prefix = format!(
        "{} reported a problem ({kind}): ",
        text_reduction::name(&sender.name)
    );
    let item = AttentionItem {
        attention_id: format!("problem:{pane}"),
        pane_id: pane.clone(),
        request_id: None,
        message: format!(
            "{prefix}{}",
            shown(
                &words,
                limits::ATTENTION_MESSAGE_BYTES.saturating_sub(prefix.len())
            )
        ),
        created_at: core.timestamp(),
    };
    let workspace = sender.workspace_id.clone();
    let result = json!({"attentionId": item.attention_id, "message": RECORDED});
    let first = core.mutate(
        connection,
        soyeht_protocol::method::AGENT_REPORT_PROBLEM,
        raw,
        |change| {
            agents::save_attention(change, &workspace, &item)?;
            agents::record_message(change, &pane, &pane, now_ms, since_ms)?;
            let items = agents::attention_in_change(change, &workspace)?;
            Ok((result, vec![model::attention_changed(&workspace, &items)]))
        },
    )?;
    if !first.repeated {
        // The words can hold a path or a secret: the log gets the kind and nothing else.
        log::event("engine.agent_problem_reported", &[("kind", &kind)]);
    }
    Ok(first.result)
}

/// `words` cut on a character boundary to at most `room` bytes, ending in the mark when cut.
fn shown(words: &str, room: usize) -> String {
    if words.len() <= room {
        return words.into();
    }
    let mut end = room.saturating_sub(CUT.len());
    while !words.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{CUT}", &words[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_report_is_cut_to_the_room_the_store_gives_with_the_mark_and_a_short_one_is_whole() {
        assert_eq!(shown("it broke", 100), "it broke");
        for room in [CUT.len(), 200, limits::ATTENTION_MESSAGE_BYTES] {
            let cut = shown(&"é".repeat(2 * limits::ATTENTION_MESSAGE_BYTES), room);
            assert!(cut.len() <= room, "{room}: {}", cut.len());
            assert!(cut.ends_with(CUT));
        }
    }
}
