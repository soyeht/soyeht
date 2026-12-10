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
use uuid::Uuid;

/// How much of a report the person's notice shows, in characters.
const SHOWN_CHARS: usize = limits::PROMPT_BYTES / 16;
const CUT: &str = "... [truncated]";
/// What the agent is told: the report reached the person, and nobody replies during the run.
const RECORDED: &str =
    "Recorded for the person. Nobody answers during this run: go on with what you can.";

impl Core {
    pub(crate) fn agent_report_problem(&mut self, connection: &str, raw: &Value) -> Result<Value> {
        let params: AgentReportProblemParams = serde_json::from_value(raw.clone())
            .map_err(|_| errors::invalid("Invalid problem report"))?;
        let sender = self.agent_sender(connection)?;
        let words = text_reduction::reduce(&params.text);
        if words.trim().is_empty() {
            return Err(errors::invalid("A problem report needs words"));
        }
        let kind = errors::wire_name(&params.kind);
        let item = AttentionItem {
            attention_id: format!("problem:{}", Uuid::new_v4()),
            pane_id: sender.pane_id.clone(),
            request_id: None,
            message: format!(
                "{} reported a problem ({kind}): {}",
                text_reduction::name(&sender.name),
                shown(&words)
            ),
            created_at: self.timestamp(),
        };
        let workspace = sender.workspace_id.clone();
        let result = json!({"attentionId": item.attention_id, "message": RECORDED});
        let first = self.mutate(
            connection,
            soyeht_protocol::method::AGENT_REPORT_PROBLEM,
            raw,
            |change| {
                agents::save_attention(change, &workspace, &item)?;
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
}

fn shown(words: &str) -> String {
    if words.chars().count() <= SHOWN_CHARS {
        return words.into();
    }
    let kept = words
        .chars()
        .take(SHOWN_CHARS - CUT.len())
        .collect::<String>();
    format!("{kept}{CUT}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_report_is_cut_with_the_mark_and_a_short_one_is_whole() {
        assert_eq!(shown("it broke"), "it broke");
        let cut = shown(&"é".repeat(2 * SHOWN_CHARS));
        assert_eq!(cut.chars().count(), SHOWN_CHARS);
        assert!(cut.ends_with(CUT));
    }
}
