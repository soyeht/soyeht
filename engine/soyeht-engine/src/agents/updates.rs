use super::{
    Changes, native_error,
    state::{InternalContinuation, Phase, ReplayedUserMessage, State},
    subagents::{self, Scope},
    tool_outcome, transcript,
};
use crate::{
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_acp::{
    session::{self, Update},
    subagents::Lifecycle,
};
use soyeht_protocol::{
    ConfigValue, TokenUsage, ToolCall, ToolStatus, TranscriptKind, TranscriptMessage,
    TranscriptRole, event,
};

fn append_replayed_user(
    store: &impl StorePort,
    pane: &str,
    state: &mut State,
    generation: u32,
    text: &str,
    message_id: Option<&str>,
    changes: &mut Changes,
) -> Result<()> {
    transcript::append_text_role(
        store,
        pane,
        state,
        generation,
        "user",
        transcript::TextChunk {
            text,
            message_id,
            subagent: None,
        },
        changes,
    )
    .map(drop)
}

pub(crate) fn update_user(
    store: &impl StorePort,
    pane: &str,
    generation: u32,
    state: &mut State,
    content: Value,
    message_id: Option<&str>,
    changes: &mut Changes,
) -> Result<()> {
    // Ordinary turns already have the accepted user prompt in the journal.
    // Only native load reconstructs it from replayed chunks.
    if state.phase != Phase::Loading {
        return Ok(());
    }
    let another_message = state
        .persona_replay
        .as_ref()
        .is_some_and(|replayed| replayed.is_another(message_id))
        || state
            .replay_user
            .as_ref()
            .is_some_and(|pending| pending.message_id.as_deref() != message_id);
    if another_message {
        finish_replayed_user(store, pane, generation, state, changes)?;
    }
    if content["type"] != "text" {
        // A replayed image or file is shown as an attachment of its message; a
        // block Soyeht cannot describe is left out instead of failing the load.
        let Some(attachment) = soyeht_acp::prompt::replayed_attachment(&content) else {
            return Ok(());
        };
        // A message with a file is never the internal continuation prompt, so
        // text held to recognize that prompt is shown first.
        if let Some(pending) = state
            .replay_user
            .as_mut()
            .filter(|pending| !pending.streaming)
        {
            pending.streaming = true;
            let text = std::mem::take(&mut pending.text);
            if !text.is_empty() {
                append_replayed_user(store, pane, state, generation, &text, message_id, changes)?;
            }
        }
        return transcript::attach_to_replayed_user(
            store, pane, state, generation, message_id, attachment, changes,
        );
    }
    let text = content["text"]
        .as_str()
        .ok_or_else(|| errors::invalid("Replay has no text"))?;
    // The persona block the engine put ahead of a prompt is not something the person wrote. Text
    // that began like it and was not is shown with the message it came with.
    let text = super::persona::filter_replayed(state, message_id, text);
    if text.is_empty() {
        return Ok(());
    }
    let text = text.as_str();
    let Some(continuation) = state
        .internal_continuation
        .clone()
        .filter(InternalContinuation::has_prompt)
    else {
        return append_replayed_user(store, pane, state, generation, text, message_id, changes);
    };
    // Adapters replay a long prompt in several chunks under one messageId.
    // Hold each user message until it is complete so the continuation prompt
    // is recognized as a whole and none of it reaches the transcript.
    let pending = state
        .replay_user
        .get_or_insert_with(|| ReplayedUserMessage {
            message_id: message_id.map(Into::into),
            text: String::new(),
            streaming: false,
        });
    let text = if pending.streaming {
        text.to_owned()
    } else {
        pending.text.push_str(text);
        if continuation.could_match(pending.text.len()) {
            return Ok(());
        }
        // Too long to be the continuation prompt: stream it as a user turn.
        pending.streaming = true;
        std::mem::take(&mut pending.text)
    };
    append_replayed_user(store, pane, state, generation, &text, message_id, changes)
}

/// Emits the held replayed user message unless it is the engine's own
/// continuation prompt, which the leading handover marker already represents.
/// The agent's reply to that prompt is a turn of the pane like any other.
pub(super) fn finish_replayed_user(
    store: &impl StorePort,
    pane: &str,
    generation: u32,
    state: &mut State,
    changes: &mut Changes,
) -> Result<()> {
    // Text that began like a persona block and never became one is the person's, and comes first.
    if let Some((held, message_id)) = super::persona::finish_replayed(state) {
        append_replayed_user(
            store,
            pane,
            state,
            generation,
            &held,
            message_id.as_deref(),
            changes,
        )?;
    }
    let Some(pending) = state.replay_user.take() else {
        return Ok(());
    };
    if pending.streaming {
        return Ok(());
    }
    if state
        .internal_continuation
        .as_ref()
        .is_some_and(|continuation| continuation.matches_replayed_prompt(&pending.text))
    {
        return Ok(());
    }
    append_replayed_user(
        store,
        pane,
        state,
        generation,
        &pending.text,
        pending.message_id.as_deref(),
        changes,
    )
}

/// The transcript item holding the latest reported state of a tool call in
/// the current prompt, if the agent has reported it.
/// `subagent` names the subagent session that reported it, if not the parent.
pub fn tracked_tool(
    store: &impl StorePort,
    earlier: &super::batch::Earlier,
    pane: &str,
    state: &State,
    subagent: Option<&str>,
    id: &str,
) -> Result<Option<TranscriptMessage>> {
    state
        .open_messages
        .get(&transcript::open_key("tool", subagent, Some(id)))
        .map(|seq| transcript::message(store, earlier, pane, *seq))
        .transpose()
        .map(Option::flatten)
}

struct ToolUpdate<'a> {
    update: bool,
    fields: &'a Value,
    subagent: Option<&'a str>,
}

/// The tool call an agent described: a status this engine does not know is refused, not stored.
fn decode_tool(tool: Value) -> Result<ToolCall> {
    serde_json::from_value(tool).map_err(|_| errors::invalid("Invalid tool update"))
}

fn update_tool(
    store: &impl StorePort,
    pane: &str,
    generation: u32,
    state: &mut State,
    tool_update: ToolUpdate<'_>,
    changes: &mut Changes,
) -> Result<()> {
    let ToolUpdate {
        update,
        fields,
        subagent,
    } = tool_update;
    let id = errors::param_str(fields, "toolCallId")?;
    if id.is_empty() || id.chars().count() > 128 {
        return Err(errors::invalid("Tool ID exceeds public protocol bounds"));
    }
    // Claude Code reports a subagent's model on the Agent call that spawned
    // it; that call is the subagent's row, not a tool row of its own.
    if subagent.is_none()
        && let Some(report) = soyeht_acp::subagents::report(fields)
        && super::subagents::reported(store, pane, state, report, changes)?
    {
        return Ok(());
    }
    let tracked = tracked_tool(store, &changes.earlier, pane, state, subagent, id)?;
    let before = tracked.as_ref().and_then(|item| item.tool.as_ref());
    let before = before.map_or(ToolStatus::Pending, |tool| tool.status.clone());
    // A wait already shown keeps updating its row.
    if tracked.is_none() && subagents::folds_wait(state, subagent, id, fields) {
        return Ok(());
    }
    let mut item = match tracked {
        Some(item) => item,
        None => transcript::new_message(
            state,
            generation,
            TranscriptRole::Assistant,
            TranscriptKind::Tool,
            String::new(),
            false,
        )?,
    };
    item.subagent_id = subagent.map(Into::into);
    let mut tool = item.tool.as_ref().map(|tool| json!(tool)).unwrap_or_else(
        || json!({"toolCallId":id,"title":"Tool","status":"pending","locations":[]}),
    );
    for name in [
        "title",
        "kind",
        "status",
        "content",
        "locations",
        "rawInput",
        "rawOutput",
    ] {
        if let Some(value) = fields.get(name) {
            tool[name] = value.clone();
        }
    }
    let mut tool = decode_tool(tool)?;
    let key = transcript::open_key("tool", subagent, Some(id));
    tool_outcome::reported(state, &key, before, &mut tool);
    item.complete = tool.status.is_finished();
    item.tool = Some(tool);
    transcript::fit_tool(&mut item)?;
    state
        .open_messages
        .insert(key, transcript::sequence(&item.seq)?);
    transcript::put(
        changes,
        pane,
        item,
        if update {
            "tool_call_update"
        } else {
            "tool_call"
        },
    )
}

fn update_plan(
    pane: &str,
    generation: u32,
    state: &mut State,
    entries: Value,
    subagent: Option<&str>,
    changes: &mut Changes,
) -> Result<()> {
    let mut item = transcript::new_message(
        state,
        generation,
        TranscriptRole::Assistant,
        TranscriptKind::Plan,
        String::new(),
        true,
    )?;
    item.subagent_id = subagent.map(Into::into);
    item.plan =
        Some(serde_json::from_value(entries).map_err(|_| errors::invalid("Invalid plan entries"))?);
    transcript::put(changes, pane, item, "plan")
}

fn update_usage(
    pane: &str,
    generation: u32,
    state: &mut State,
    value: &Value,
    changes: &mut Changes,
) -> Result<()> {
    let used = value["used"]
        .as_u64()
        .ok_or_else(|| errors::invalid("Invalid token usage"))?;
    let size = value["size"]
        .as_u64()
        .ok_or_else(|| errors::invalid("Invalid context size"))?;
    let mut item = transcript::new_message(
        state,
        generation,
        TranscriptRole::Assistant,
        TranscriptKind::Usage,
        String::new(),
        true,
    )?;
    item.usage = Some(TokenUsage {
        input_tokens: None,
        output_tokens: None,
        total_tokens: used.to_string(),
        context_size: Some(size.to_string()),
    });
    transcript::put(changes, pane, item, "usage")
}

fn configuration_event(
    pane: &str,
    generation: u32,
    state: &mut State,
    text: &str,
    changes: &mut Changes,
) -> Result<()> {
    let item = transcript::new_message(
        state,
        generation,
        TranscriptRole::System,
        TranscriptKind::System,
        text.into(),
        true,
    )?;
    changes.messages.push(item.clone());
    if !changes.replay_messages {
        changes.events.push((event::PANE_UPDATE.into(),json!({"paneId":pane,"kind":"config_option_update","generation":generation,"seq":item.seq,"localId":item.local_id,"options":state.options.values,"text":item.text})));
    }
    Ok(())
}

fn update_configuration(
    pane: &str,
    generation: u32,
    state: &mut State,
    options: soyeht_acp::config::Options,
    changes: &mut Changes,
) -> Result<()> {
    super::configuration::agent_changed(state, options)?;
    configuration_event(
        pane,
        generation,
        state,
        "Agent updated its configuration",
        changes,
    )
}

/// Takes in the mode the agent moved itself to.
pub(super) fn mode_changed(state: &mut State, mode: String) -> Result<()> {
    let mut options = state.options.clone();
    if super::configuration::engine_policy(state).is_none()
        && let Some(option) = options.mode_mut()
    {
        option.current_value = ConfigValue::V0(mode);
    }
    super::configuration::agent_changed(state, options)
}

fn update_mode(
    pane: &str,
    generation: u32,
    state: &mut State,
    mode: String,
    changes: &mut Changes,
) -> Result<()> {
    mode_changed(state, mode)?;
    configuration_event(pane, generation, state, "Agent updated its mode", changes)
}

/// Where a session update lands and when it happened, if it is live.
struct Context<'a> {
    pane: &'a str,
    generation: u32,
    timestamp: Option<&'a str>,
}

/// Subagent lifecycle reports, from the parent session or a subagent's own.
fn update_subagent_lifecycle(
    store: &impl StorePort,
    context: &Context<'_>,
    state: &mut State,
    owner: Scope<'_>,
    lifecycle: Lifecycle,
    changes: &mut Changes,
) -> Result<()> {
    match lifecycle {
        Lifecycle::Spawned(spawned) => subagents::spawned(
            store,
            context.pane,
            context.generation,
            state,
            spawned,
            subagents::Spawn {
                owner,
                timestamp: context.timestamp,
            },
            changes,
        ),
        Lifecycle::Finished(session, outcome) => subagents::finished(
            store,
            context.pane,
            state,
            &session,
            outcome,
            context.timestamp,
            changes,
        ),
    }
}

/// A subagent's own activity stays under its row. Its accounting, mode, and
/// configuration are its own, not the pane's, and its prompt is the row's task.
fn update_in_subagent(
    store: &impl StorePort,
    context: &Context<'_>,
    state: &mut State,
    subagent: &str,
    update: Update,
    changes: &mut Changes,
) -> Result<bool> {
    let Context {
        pane, generation, ..
    } = *context;
    match update {
        Update::Message {
            thought,
            content,
            message_id,
        } => {
            let text = text_block(&content)?;
            let written = transcript::append_text(
                store,
                pane,
                state,
                generation,
                thought,
                transcript::TextChunk {
                    text,
                    message_id: message_id.as_deref(),
                    subagent: Some(subagent),
                },
                changes,
            )?;
            if let Some(seq) = written.filter(|_| !thought) {
                subagents::wrote(state, subagent, seq);
            }
        }
        Update::Tool { update, fields } => update_tool(
            store,
            pane,
            generation,
            state,
            ToolUpdate {
                update,
                fields: &fields,
                subagent: Some(subagent),
            },
            changes,
        )?,
        Update::Plan(entries) => {
            update_plan(pane, generation, state, entries, Some(subagent), changes)?
        }
        Update::Subagent(lifecycle) => update_subagent_lifecycle(
            store,
            context,
            state,
            Scope::Subagent(subagent),
            lifecycle,
            changes,
        )?,
        // A subagent's configuration is not the pane's, but its model is the row's.
        Update::Configuration(options) => {
            match soyeht_acp::subagents::configured_model(subagent, &options) {
                Some(report) => subagents::reported(store, pane, state, report, changes)?,
                None => return Ok(false),
            };
        }
        Update::UserMessage { .. } | Update::Usage(_) | Update::Mode(_) | Update::Commands(_) => {
            return Ok(false);
        }
    }
    Ok(true)
}

fn text_block(content: &Value) -> Result<&str> {
    if content["type"] != "text" {
        return Err(errors::invalid("This pane accepts text response blocks"));
    }
    content["text"]
        .as_str()
        .ok_or_else(|| errors::invalid("Text response has no text"))
}

pub fn update(
    store: &impl StorePort,
    pane: &str,
    generation: u32,
    state: &mut State,
    params: &Value,
    timestamp: &str,
    changes: &mut Changes,
) -> Result<bool> {
    let probing = matches!(
        state.phase,
        Phase::ProbeLoad | Phase::ProbeList | Phase::ProbeConfig
    );
    let expected = if probing {
        state.probe_session_id.as_deref()
    } else {
        state.session_id.as_deref()
    };
    let Some(expected) = expected else {
        return super::held_updates::without_session(state, params);
    };
    let update = session::update(
        |session| session == expected || (!probing && state.subagents.contains_key(session)),
        params,
    )
    .map_err(native_error)?;
    if probing {
        return Ok(false);
    }
    let Some(update) = update else {
        return Ok(false);
    };
    let session = params["sessionId"].as_str().unwrap_or_default();
    let context = Context {
        pane,
        generation,
        timestamp: (state.phase != Phase::Loading).then_some(timestamp),
    };
    if state.phase == Phase::Loading {
        follow_replay(store, &context, state, &update, changes)?;
    }
    match subagents::scope(state, session) {
        Scope::Parent => update_in_parent(store, &context, state, update, changes),
        Scope::Hidden => Ok(false),
        Scope::Subagent(subagent) => {
            update_in_subagent(store, &context, state, subagent, update, changes)
        }
    }
}

/// Native replay: each change of speaker ends the previous one's open items.
fn follow_replay(
    store: &impl StorePort,
    context: &Context<'_>,
    state: &mut State,
    update: &Update,
    changes: &mut Changes,
) -> Result<()> {
    let Context {
        pane, generation, ..
    } = *context;
    changes.replay_messages = true;
    let role = match update {
        Update::Message { thought: true, .. } => "thought",
        Update::Message { .. } => "message",
        Update::UserMessage { .. } => "user",
        _ => "other",
    };
    if state.replay_role.as_deref() != Some(role) {
        finish_replayed_user(store, pane, generation, state, changes)?;
        transcript::complete(store, pane, state, changes)?;
        state.replay_role = Some(role.into());
    }
    Ok(())
}

fn update_in_parent(
    store: &impl StorePort,
    context: &Context<'_>,
    state: &mut State,
    update: Update,
    changes: &mut Changes,
) -> Result<bool> {
    let Context {
        pane, generation, ..
    } = *context;
    let observed_turn_output = update.is_turn_output();
    match update {
        Update::UserMessage {
            content,
            message_id,
        } => {
            update_user(
                store,
                pane,
                generation,
                state,
                content,
                message_id.as_deref(),
                changes,
            )?;
        }
        Update::Message {
            thought,
            content,
            message_id,
        } => {
            transcript::append_text(
                store,
                pane,
                state,
                generation,
                thought,
                transcript::TextChunk {
                    text: text_block(&content)?,
                    message_id: message_id.as_deref(),
                    subagent: None,
                },
                changes,
            )?;
        }
        Update::Tool { update, fields } => {
            update_tool(
                store,
                pane,
                generation,
                state,
                ToolUpdate {
                    update,
                    fields: &fields,
                    subagent: None,
                },
                changes,
            )?;
        }
        Update::Plan(entries) => {
            update_plan(pane, generation, state, entries, None, changes)?;
        }
        Update::Subagent(lifecycle) => {
            update_subagent_lifecycle(store, context, state, Scope::Parent, lifecycle, changes)?;
        }
        Update::Usage(value) => update_usage(pane, generation, state, &value, changes)?,
        Update::Configuration(options) => {
            update_configuration(pane, generation, state, options, changes)?;
        }
        Update::Mode(mode) => update_mode(pane, generation, state, mode, changes)?,
        Update::Commands(commands) => {
            super::commands::replace(pane, state, commands, changes);
        }
    }
    Ok(observed_turn_output)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client shows the line as the event brings it, so the event and the transcript must
    /// say the same for each way an agent changes its own configuration.
    #[test]
    fn a_configuration_change_sends_the_line_it_writes_in_the_transcript() {
        let change = |apply: fn(&mut State, &mut Changes) -> Result<()>| {
            let mut state = crate::test_panes::ready_agent_state();
            let mut changes = Changes::default();
            apply(&mut state, &mut changes).unwrap();
            let [item] = changes.messages.as_slice() else {
                panic!("one transcript line")
            };
            let [(name, event)] = changes.events.as_slice() else {
                panic!("one event")
            };
            assert_eq!(name, event::PANE_UPDATE);
            assert_eq!(event["localId"], json!(item.local_id));
            assert_eq!(event["text"], json!(item.text));
            item.text.clone()
        };
        let configuration = change(|state, changes| {
            let options = state.options.clone();
            update_configuration("p", 1, state, options, changes)
        });
        assert_eq!(configuration, "Agent updated its configuration");
        let mode = change(|state, changes| update_mode("p", 1, state, "plan".into(), changes));
        assert_eq!(mode, "Agent updated its mode");
    }

    #[test]
    fn a_tool_status_the_engine_does_not_know_is_refused_not_stored() {
        let tool = |status| json!({"toolCallId":"t","title":"Read","status":status,"locations":[]});
        assert!(decode_tool(tool("completed")).is_ok());
        let refused = decode_tool(tool("paused")).unwrap_err();
        assert!(
            matches!(&refused, errors::Error::InvalidParams(text) if text == "Invalid tool update"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_replayed_attachment_in_another_message_settles_a_held_continuation_prompt() {
        let store = crate::ports::testing::MemoryStore::default();
        let mut state = crate::test_panes::ready_agent_state();
        state.phase = Phase::Loading;
        let mut continuation = InternalContinuation::default();
        continuation.record_prompt("internal continuation prompt");
        state.internal_continuation = Some(continuation);
        let mut changes = Changes::default();

        let prompt = json!({"type": "text", "text": "internal continuation prompt"});
        update_user(&store, "p", 1, &mut state, prompt, Some("m1"), &mut changes).unwrap();
        let attachment = json!({"type": "image", "mimeType": "image/png", "data": "AAAA"});
        update_user(
            &store,
            "p",
            1,
            &mut state,
            attachment,
            Some("m2"),
            &mut changes,
        )
        .unwrap();
        finish_replayed_user(&store, "p", 1, &mut state, &mut changes).unwrap();

        let [item] = changes.messages.as_slice() else {
            panic!(
                "expected one attachment message, got {:?}",
                changes.messages
            );
        };
        assert_eq!(item.role, TranscriptRole::User);
        assert!(item.text.is_empty());
        assert_eq!(item.attachments.as_ref().map(Vec::len), Some(1));
    }
}
