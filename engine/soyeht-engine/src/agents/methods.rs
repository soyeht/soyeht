use super::{Changes, peer};
use crate::model::{self, turn_ended};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    ports::StorePort,
    text_reduction,
};
use serde_json::{Value, json};
use soyeht_acp::client;
use soyeht_protocol::TurnStopReason;
use soyeht_protocol::{
    AgentMessageKind, AgentMessageSource, Pane, PaneMode, PaneState, PromptItem, PromptOrigin,
    event, limits, method,
};
use soyeht_store::agents;
use std::collections::BTreeMap;

pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        method::PANE_PROMPT
            | method::PANE_QUEUE_LIST
            | method::PANE_QUEUE_REMOVE
            | method::PANE_QUEUE_RESUME
            | method::PANE_CANCEL
            | method::PANE_CONFIG_SET
            | method::PANE_TRANSCRIPT
            | method::PANE_DRAFT
    )
}

/// The methods an agent or chief binding calls on its own account and on the other panes: the roster,
/// a message, a problem report and a chief's opening of a pane.
pub(crate) fn handles_peer(method: &str) -> bool {
    matches!(
        method,
        method::AGENT_LIST
            | method::AGENT_MESSAGE
            | method::AGENT_REPORT_PROBLEM
            | method::AGENT_PANE_OPEN
    )
}

/// How many of the panes a name matches an error lists.
const LISTED: usize = 8;

/// Why a message to a web page is refused. A page has no input line and no harness; a message
/// for it would go to the agent pane that created it, and the engine does not record one (ADR 0165).
const WEB_PANE_REASON: &str = "This page has no recorded creator to receive messages";

/// Why a message to a terminal pane is refused: delivery into a terminal is not built yet.
const TERMINAL_PANE_REASON: &str = "A terminal pane cannot receive messages yet";

/// The `pane.queued` event of a pane. A message another pane sent also names the sender and the
/// recipient, so a client shows it flowing between the two panes (ADR 0188).
pub(crate) fn queued(
    pane: &str,
    state: &super::state::State,
    now_ms: i64,
    sender: Option<(AgentMessageSource, String)>,
) -> Result<(String, Value)> {
    crate::model::pane_queued_from(
        pane,
        state.queue.len(),
        state.queue.iter().map(|p| p.prompt_id.clone()).collect(),
        state.draft_until_ms > now_ms,
        sender,
    )
}

pub(super) fn message_retry_after(times: &[i64], now_ms: i64) -> Option<u32> {
    if times.len() < limits::AGENT_MESSAGES_PER_WINDOW {
        return None;
    }
    let window_ms = (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000;
    let wait_ms = times[0]
        .saturating_add(window_ms)
        .saturating_sub(now_ms)
        .max(1);
    Some((wait_ms.saturating_add(999) / 1000).min(u32::MAX as i64) as u32)
}

fn read_agent_state(
    store: &impl StorePort,
    method: &str,
    params: &Value,
    pane: &str,
    state: &super::state::State,
    now_ms: i64,
) -> Result<Option<Value>> {
    if method == method::PANE_QUEUE_LIST {
        return Ok(Some(json!(state.queue_page(
            params["cursor"].as_str(),
            params["limit"].as_u64().unwrap_or(64) as usize,
            now_ms
        )?)));
    }
    if method == method::PANE_TRANSCRIPT {
        let before = params["before"]
            .as_str()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| errors::invalid("Transcript cursor is invalid"))?;
        return store
            .agent_transcript(
                pane,
                before,
                params["limit"].as_u64().unwrap_or(100) as usize,
            )
            .map(|value| json!(value))
            .map(Some)
            .map_err(errors::storage);
    }
    Ok(None)
}

fn prompt_origin(params: &Value) -> Result<PromptOrigin> {
    params
        .get("origin")
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|_| errors::invalid("Prompt origin is invalid"))
        })
        .transpose()
        .map(|origin| origin.unwrap_or(PromptOrigin::Human))
}

/// A prompt joined the queue: clients learn of it, and a pane that waits for
/// sign-in reacts to a prompt of the person.
fn prompt_queued(
    pane: &str,
    state: &mut super::state::State,
    saved: &crate::model::StoredPane,
    changes: &mut Changes,
    now_ms: i64,
    prompt: &soyeht_protocol::PromptItem,
) -> Result<()> {
    changes.events.push(queued(pane, state, now_ms, None)?);
    super::sign_in::prompt_arrived(state, saved, changes, &prompt.origin)
}

/// Gives a paused queue back and tells the clients; a queue that is not paused changes nothing.
fn resume_queue(pane: &str, state: &mut super::state::State, changes: &mut Changes) {
    if state.queue_paused {
        state.queue_paused = false;
        changes.events.push((
            event::PANE_QUEUE_RESUMED.into(),
            json!({"paneId":pane,"paused":false}),
        ));
    }
}

pub(crate) fn cancel(
    store: &impl StorePort,
    pane: &str,
    state: &mut super::state::State,
    saved: &mut crate::model::StoredPane,
    changes: &mut Changes,
    now_ms: i64,
    timestamp: &str,
) -> Result<Value> {
    // An interruption holds what already waits, so the person can look at it before it runs.
    // A cancel with no turn to interrupt changes nothing, and one with nothing waiting holds
    // nothing: the next message the person sends runs at once, as it does in the plain CLI.
    if state.active.is_some() && !state.queue_paused && !state.queue.is_empty() {
        state.queue_paused = true;
        changes.events.push((
            event::PANE_QUEUE_PAUSED.into(),
            json!({"paneId":pane,"paused":true,"reason":"interrupted"}),
        ));
    }
    let mut result = json!({"paneId":pane,"cancelling":state.active.is_some()});
    let Some(prompt) = &state.active else {
        return Ok(result);
    };
    result["promptId"] = json!(prompt.prompt_id);
    if state.cancel_at_ms.is_some() {
        return Ok(result);
    }
    state.cancel_at_ms = Some(now_ms);
    state.cancel_sent_ms = Some(now_ms);
    saved.pane.state = PaneState::Cancelling;
    saved.pane.phrase = "Cancelling agent turn".into();
    changes.outgoing.push(client::cancel(errors::invariant(
        state.session_id.as_deref(),
        "Active prompt has no native session",
    )?));
    super::questions::decide_open_as_system(store, pane, state, changes, timestamp)?;
    Ok(result)
}

impl Core {
    /// The pane a connection is bound to: an agent pane, or a terminal pane whose process the
    /// connection presented the binding of (checked at every request, `authenticated_scope`).
    pub(super) fn agent_sender(&self, connection: &str) -> Result<Pane> {
        let sender_id = self
            .clients
            .get(connection)
            .and_then(|client| client.actor.as_ref())
            .and_then(|actor| actor.pane_id.as_deref())
            .ok_or_else(|| errors::forbidden_role("Agent binding required"))?;
        Ok(self
            .panes
            .get(sender_id)
            .filter(|pane| {
                !pane.stored.closed
                    && matches!(pane.stored.pane.mode, PaneMode::Agent | PaneMode::Terminal)
            })
            .ok_or_else(|| errors::not_found("Sender pane not found"))?
            .stored
            .pane
            .clone())
    }

    /// The methods an agent binding may call: `agent.list`, `agent.message`,
    /// `agent.report_problem` and, for a chief, `agent.pane.open`. A list may wait for a scan of the
    /// terminals (`terminal_foreground`), and a pane with a process replies once the supervisor has
    /// started it, so either can be an offloaded request.
    pub(crate) fn agent_peer(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Outcome> {
        if method == method::AGENT_LIST {
            let sender = self.agent_sender(connection)?;
            return self.agent_list(sender);
        }
        if method == method::AGENT_REPORT_PROBLEM {
            return super::problem::report(self, connection, params).map(Outcome::Reply);
        }
        if method == method::AGENT_PANE_OPEN {
            return super::pane_open::open(self, connection, params);
        }
        self.agent_peer_method(connection, method, params)
            .map(Outcome::Reply)
    }

    pub fn agent_peer_method(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        let sender = self.agent_sender(connection)?;
        let sender_id = sender.pane_id.clone();
        let target_id = self.peer_target(&sender, params)?;
        let target_id = target_id.as_str();
        let target = self.peer_pane(&sender_id, target_id)?;
        let mut state = self.agent_state(target_id)?;
        if state.harness_switch.is_some() {
            return Err(errors::pane_busy("Target agent is switching harness"));
        }
        // A prompt from an agent is not a person's: it carries text an agent read somewhere. A
        // pane the person put in full access acts on it with nothing left to ask.
        if self.agent_in_full_access(&state) {
            return Err(errors::forbidden_role(
                "An agent cannot send a message to a pane that is in full access",
            ));
        }
        let now_ms = self.now_ms();
        let window_ms = (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000;
        let since_ms = now_ms.saturating_sub(window_ms);
        let times = agents::message_times(&self.store, &sender_id, target_id, since_ms)
            .map_err(errors::storage)?;
        if let Some(retry_after_sec) = message_retry_after(&times, now_ms) {
            return Err(errors::rate_limited(
                "Agent message rate limit reached for this recipient",
                retry_after_sec,
            ));
        }
        // The engine builds the bytes the recipient receives: the text is reduced here, once, and
        // the queue, the transcript and the harness all hold the reduced form.
        let text = text_reduction::reduce(errors::param_str(params, "text")?);
        if text.trim().is_empty() {
            return Err(errors::invalid("The message has no printable text"));
        }
        let source = self.peer_source(&sender)?;
        let prompt_id = {
            let open: Vec<&PromptItem> = state.queue.iter().chain(&state.active).collect();
            peer::fresh_prompt_id(&open)
                .ok_or_else(|| errors::pane_busy("Too many open messages to number another"))?
        };
        let prompt =
            state.enqueue_identified(prompt_id, text, PromptOrigin::Automatic, self.timestamp())?;
        let item = state
            .queue
            .iter_mut()
            .find(|item| item.prompt_id == prompt.prompt_id)
            .ok_or_else(|| errors::internal("Accepted agent message disappeared from queue"))?;
        item.agent_message = Some(source.clone());
        let mut changes = Changes {
            message_rate: Some((sender_id, target_id.to_owned(), now_ms, since_ms)),
            ..Changes::default()
        };
        let target_name = text_reduction::name(&target.pane.name);
        let flow = Some((source, target_name));
        changes
            .events
            .push(queued(target_id, &state, now_ms, flow)?);
        let result = json!({
            "promptId":prompt.prompt_id,
            "queued":true,
            "messageId":peer::message_label(&prompt.prompt_id),
        });
        Ok(self
            .commit_agent(
                target,
                state,
                changes,
                Some((connection, method, params)),
                result,
            )?
            .result)
    }
    /// The open agent pane `target_id`, which a message from `sender_id` may be queued in. A web
    /// page and a terminal pane are panes a name or an id can reach, and the reason they cannot
    /// take a message is the answer, not "not found".
    fn peer_pane(&self, sender_id: &str, target_id: &str) -> Result<crate::model::StoredPane> {
        let pane = self
            .panes
            .get(target_id)
            .filter(|pane| !pane.stored.closed && pane.stored.pane.pane_id != sender_id)
            .map(|pane| &pane.stored)
            .ok_or_else(|| errors::not_found("Target pane not found"))?;
        match pane.pane.mode {
            PaneMode::Agent => crate::moves::refuse_message(&pane.pane).map(|()| pane.clone()),
            PaneMode::Web => Err(errors::not_found(WEB_PANE_REASON)),
            PaneMode::Terminal => Err(errors::not_found(TERMINAL_PANE_REASON)),
            PaneMode::Editor | PaneMode::Writing => {
                Err(errors::not_found("Target pane is not an agent pane"))
            }
        }
    }

    /// The pane `params` addresses with exactly one of `targetPaneId` and `targetName`.
    pub(crate) fn peer_target(&self, sender: &Pane, params: &Value) -> Result<String> {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        match (text("targetPaneId"), text("targetName")) {
            (Some(pane), None) => Ok(pane.to_owned()),
            (None, Some(name)) => self.peer_by_name(sender, name, text("inReplyTo")),
            _ => Err(errors::invalid(
                "Give exactly one of targetPaneId and targetName",
            )),
        }
    }

    /// The pane `name` names. A reply (`in_reply_to`, the id of a message `sender` has open) goes
    /// first to the pane that sent that message, among every pane of that name in every workspace;
    /// the id is only a hint and a stale or unknown one decides nothing. Otherwise a name that
    /// exactly one agent pane of the sender's own workspace carries is that pane, as it was before
    /// names reached other workspaces; when the own workspace has none or several, the agent panes
    /// of every workspace count, and several are an error that lists them. A name no agent pane
    /// carries may still be a terminal pane or a web page, which says why it takes no message.
    fn peer_by_name(&self, sender: &Pane, name: &str, in_reply_to: Option<&str>) -> Result<String> {
        let wanted = text_reduction::folded(name);
        let carries = |pane: &&Pane| text_reduction::folded(&pane.name) == wanted;
        let matches: Vec<&Pane> = self.peers_of(sender).filter(carries).collect();
        if let Some(replied) = self.reply_sender(sender, in_reply_to, &matches) {
            return Ok(replied);
        }
        let own: Vec<&Pane> = matches
            .iter()
            .copied()
            .filter(|pane| pane.workspace_id == sender.workspace_id)
            .collect();
        match (own.as_slice(), matches.as_slice()) {
            ([pane], _) | ([], [pane]) => Ok(pane.pane_id.clone()),
            (_, []) => Err(errors::not_found(
                match self.unreceiving_panes(sender).find(carries) {
                    Some(pane) if pane.mode == PaneMode::Web => WEB_PANE_REASON.to_owned(),
                    Some(_) => TERMINAL_PANE_REASON.to_owned(),
                    None => format!("No agent pane is named {}", text_reduction::name(name)),
                },
            )),
            (_, several) => Err(errors::invalid(self.ambiguous_name(name, several))),
        }
    }

    /// The pane that sent the open message `id` of `sender`, when it is one of `candidates`.
    fn reply_sender(
        &self,
        sender: &Pane,
        id: Option<&str>,
        candidates: &[&Pane],
    ) -> Option<String> {
        let Ok(state) = self.agent_state(&sender.pane_id) else {
            return None;
        };
        let open: Vec<&PromptItem> = state.queue.iter().chain(&state.active).collect();
        let from = &peer::open_message(&open, id?)?
            .agent_message
            .as_ref()?
            .pane_id;
        candidates
            .iter()
            .find(|pane| &pane.pane_id == from)
            .map(|pane| pane.pane_id.clone())
    }

    /// The panes `sender` may address by name: the other open agent panes of every workspace.
    pub(crate) fn peers_of<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
        self.open_panes_of(sender)
            .filter(|pane| pane.mode == PaneMode::Agent)
    }

    /// The other open panes a name can reach but that take no message: terminals and web pages.
    fn unreceiving_panes<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
        self.open_panes_of(sender)
            .filter(|pane| matches!(pane.mode, PaneMode::Terminal | PaneMode::Web))
    }

    fn open_panes_of<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
        self.panes
            .values()
            .filter(|pane| !pane.stored.closed)
            .map(|pane| &pane.stored.pane)
            .filter(move |pane| pane.pane_id != sender.pane_id)
    }

    /// The name of a workspace as a message shows it.
    fn workspace_label(&self, workspace_id: &str) -> String {
        model::workspace(&self.store, workspace_id)
            .map(|workspace| text_reduction::name(&workspace.name))
            .unwrap_or_else(|_| workspace_id.to_owned())
    }

    /// What `agent.list` answers `sender`: the agent panes it may message and the terminal panes
    /// that run a known harness (`terminal_foreground`), in every workspace, its own workspace
    /// first, each with its harness and the workspace it is in. A listed terminal is named and
    /// takes no message yet (`TERMINAL_PANE_REASON`).
    pub(crate) fn peer_listing(&self, sender: &Pane) -> Value {
        // One read of the store per workspace, not per pane: this runs under the Core lock.
        let mut labels: BTreeMap<&str, String> = BTreeMap::new();
        let mut items: Vec<(bool, String, String, AgentMessageSource)> = Vec::new();
        let agents = self.peers_of(sender).filter_map(|pane| {
            let running = self.agents.get(&pane.pane_id)?;
            Some((
                pane,
                running.state.launch.name.as_str(),
                AgentMessageKind::Agent,
            ))
        });
        let terminals = self
            .unreceiving_panes(sender)
            .filter(|pane| pane.mode == PaneMode::Terminal)
            .filter_map(|pane| {
                let harness = pane.terminal_harness.as_ref()?;
                Some((pane, harness.name.as_str(), AgentMessageKind::Terminal))
            });
        for (pane, harness, kind) in agents.chain(terminals) {
            let workspace = labels
                .entry(pane.workspace_id.as_str())
                .or_insert_with(|| self.workspace_label(&pane.workspace_id))
                .clone();
            items.push((
                pane.workspace_id != sender.workspace_id,
                text_reduction::folded(&workspace),
                pane.workspace_id.clone(),
                AgentMessageSource {
                    pane_id: pane.pane_id.clone(),
                    name: text_reduction::name(&pane.name),
                    harness: text_reduction::name(harness),
                    kind: Some(kind),
                    workspace_name: Some(workspace),
                },
            ));
        }
        // Stable: the panes of one workspace keep their order.
        items.sort_by(|left, right| (left.0, &left.1, &left.2).cmp(&(right.0, &right.1, &right.2)));
        let items: Vec<AgentMessageSource> = items.into_iter().map(|item| item.3).collect();
        json!({"items":items})
    }

    /// The sender of a message as the recipient's queue and transcript record it.
    pub(crate) fn peer_source(&self, sender: &Pane) -> Result<AgentMessageSource> {
        let (harness, kind) = match sender.mode {
            // The name `agent.list` gives the pane, so a message and the list agree.
            PaneMode::Terminal => (
                text_reduction::name(
                    sender
                        .terminal_harness
                        .as_ref()
                        .map_or("Terminal", |harness| harness.name.as_str()),
                ),
                AgentMessageKind::Terminal,
            ),
            _ => {
                let running = self
                    .agents
                    .get(&sender.pane_id)
                    .ok_or_else(|| errors::invalid("Sender ACP session required"))?;
                (
                    text_reduction::name(&running.state.launch.name),
                    AgentMessageKind::Agent,
                )
            }
        };
        Ok(AgentMessageSource {
            pane_id: sender.pane_id.clone(),
            name: text_reduction::name(&sender.name),
            harness,
            kind: Some(kind),
            workspace_name: Some(self.workspace_label(&sender.workspace_id)),
        })
    }

    fn ambiguous_name(&self, name: &str, matches: &[&Pane]) -> String {
        let listed: Vec<String> = matches
            .iter()
            .take(LISTED)
            .map(|pane| {
                format!(
                    "{} (workspace {}, pane {})",
                    text_reduction::name(&pane.name),
                    self.workspace_label(&pane.workspace_id),
                    pane.pane_id
                )
            })
            .collect();
        let more = matches.len().saturating_sub(LISTED);
        let rest = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        format!(
            "Several panes are named {}: {}{rest}. Message one of them with targetPaneId",
            text_reduction::name(name),
            listed.join("; ")
        )
    }
    pub fn close_agent(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let pane = errors::param_str(params, "paneId")?;
        if self.agent_state(pane)?.harness_switch.is_some() {
            return Err(errors::pane_busy("Harness switch is still pending"));
        }
        let task_owner_loss = self.task_owner_loss(pane, "returned: the pane closed")?;
        let mut state = self.agent_state(pane)?;
        let mut saved = self.pane(pane)?.stored.clone();
        let instance = saved.instance_id.clone();
        let child_instances: Vec<_> = state
            .terminals
            .values()
            .filter_map(|t| t.instance_id.clone())
            .collect();
        let mut changes = Changes {
            clear_attention: true,
            retire_instance: instance.clone().zip(saved.supervisor_id.clone()),
            clear_replay: true,
            task_owner_loss,
            // Closing a pane is the person's choice, not a fault of its harness.
            setup_unaffected: true,
            ..Changes::default()
        };
        super::questions::decide_open_as_system(
            &self.store,
            pane,
            &mut state,
            &mut changes,
            &self.timestamp(),
        )?;
        changes.outgoing.clear();
        super::transcript::close(&self.store, pane, &mut state, &mut changes)?;
        if let Some(user) = state.operation_user.take() {
            changes.completed_user = Some(super::pending::Completion {
                user,
                result: Err(errors::wire(errors::harness_unavailable(
                    "Agent pane was closed before confirmation",
                ))),
            });
        }
        state.operation = None;
        if let Some(prompt) = state.active.take() {
            changes.events.push(turn_ended(
                pane,
                prompt.prompt_id,
                TurnStopReason::Cancelled,
            )?);
        }
        state.release_held_updates();
        state.phase = super::state::Phase::Faulted;
        saved.pane.state = PaneState::Dead;
        saved.pane.phrase = "Agent pane closed".into();
        changes.workspace_layout = self.prepare_pane_close(&mut saved, &mut changes.events)?;
        let result = self
            .commit_agent(
                saved,
                state,
                changes,
                Some((connection, method::PANE_CLOSE, params)),
                json!({"paneId":pane}),
            )?
            .result;
        if let Some(instance_id) = instance {
            // Closure intent is durable; reconciliation completes it if this
            // supervisor request fails or the engine exits before sending it.
            self.send_later(soyeht_ptyd::wire::Request::Close { instance_id });
        }
        for instance_id in child_instances {
            self.send_later(soyeht_ptyd::wire::Request::Close { instance_id });
        }
        Ok(result)
    }

    pub fn agent_method(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        prompt_attachments: Vec<super::attachments::PreparedAttachment>,
    ) -> Result<Value> {
        let pane = errors::param_str(params, "paneId")?;
        let mut state = self.agent_state(pane)?;
        let mut saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes::default();
        let now_ms = self.now_ms();
        let timestamp = self.timestamp();
        if matches!(
            method,
            method::PANE_PROMPT
                | method::PANE_CONFIG_SET
                | method::PANE_DRAFT
                | method::PANE_QUEUE_REMOVE
                | method::PANE_QUEUE_RESUME
        ) {
            crate::moves::refuse_busy(&saved.pane)?;
        }
        if let Some(result) = read_agent_state(&self.store, method, params, pane, &state, now_ms)? {
            return Ok(result);
        }
        if state.harness_switch.is_some() {
            return Err(errors::pane_busy("Harness switch is still pending"));
        }
        let result = match method {
            method::PANE_PROMPT => {
                changes.clear_attention = true;
                let origin = prompt_origin(params)?;
                if origin == PromptOrigin::Human {
                    // Sending the composer's text ends its draft in the same
                    // commit, so held agent messages follow it, never precede it.
                    state.draft_until_ms = 0;
                }
                let attachments = (!prompt_attachments.is_empty()).then(|| {
                    prompt_attachments
                        .iter()
                        .map(|prepared| prepared.attachment.clone())
                        .collect()
                });
                let prompt = state.enqueue_with_attachments(
                    errors::param_str(params, "text")?.into(),
                    origin,
                    timestamp.clone(),
                    attachments,
                )?;
                // Staged bytes are written only once the queue accepted the
                // prompt, and before the commit that names their paths.
                for prepared in &prompt_attachments {
                    prepared.publish()?;
                }
                prompt_queued(pane, &mut state, &saved, &mut changes, now_ms, &prompt)?;
                json!({"promptId":prompt.prompt_id,"queued":true})
            }
            method::PANE_QUEUE_REMOVE => {
                let prompt = errors::param_str(params, "promptId")?;
                let removed = state.remove(prompt)?;
                if removed {
                    changes.events.push(queued(pane, &state, now_ms, None)?);
                    // An interruption holds what waits: with nothing left there is nothing to
                    // hold, and a pause nobody can see must not swallow the next message.
                    if state.queue.is_empty() {
                        resume_queue(pane, &mut state, &mut changes);
                    }
                }
                json!({"promptId":prompt,"removed":removed})
            }
            method::PANE_DRAFT => {
                let active = errors::param_bool(params, "active")?;
                state.draft_until_ms = if active { now_ms + 10_000 } else { 0 };
                changes.events.push(queued(pane, &state, now_ms, None)?);
                json!({"active":active})
            }
            method::PANE_CANCEL => cancel(
                &self.store,
                pane,
                &mut state,
                &mut saved,
                &mut changes,
                now_ms,
                &timestamp,
            )?,
            method::PANE_QUEUE_RESUME => {
                resume_queue(pane, &mut state, &mut changes);
                json!({"paneId":pane,"paused":false})
            }
            method::PANE_CONFIG_SET => self.set_agent_config(
                connection,
                params,
                pane,
                &mut state,
                &mut changes,
                (timestamp, now_ms),
            )?,
            _ => {
                return Err(errors::invalid("Agent method unavailable"));
            }
        };
        Ok(self
            .commit_agent(
                saved,
                state,
                changes,
                Some((connection, method, params)),
                result,
            )?
            .result)
    }
}

impl Core {
    /// `pane.config.set`: starts the change of one option. A person who sets a mode of a pane
    /// an agent started that goes beyond the ceiling that agent put on it lifts the ceiling
    /// (contract 03, R24); a mode within it leaves it. An agent binding cannot reach this method.
    fn set_agent_config(
        &self,
        connection: &str,
        params: &Value,
        pane: &str,
        state: &mut super::state::State,
        changes: &mut Changes,
        (started_at, now_ms): (String, i64),
    ) -> Result<Value> {
        let config_id = errors::param_str(params, "configId")?;
        let value: soyeht_protocol::ConfigValue =
            serde_json::from_value(params["value"].clone())
                .map_err(|_| errors::invalid("Configuration value is invalid"))?;
        let user = super::pending::UserOperation {
            scope: self.clients[connection].scope.clone(),
            key: errors::param_str(params, "idempotencyKey")?.into(),
        };
        let sets_mode = state
            .options
            .mode()
            .is_some_and(|option| option.id == config_id);
        let result = match super::configuration::begin(
            state,
            pane,
            super::configuration::ChangeRequest {
                config: config_id,
                value: value.clone(),
                user: Some(user),
                started_at,
                now_ms,
            },
            changes,
        )? {
            Some(operation_id) => json!({"_nativePending":operation_id}),
            None => super::configuration::applied(&value),
        };
        let by_person = self.clients[connection]
            .actor
            .as_ref()
            .is_some_and(|actor| actor.role.is_person());
        let beyond_ceiling = match (&value, &state.mode_ceiling) {
            (soyeht_protocol::ConfigValue::V0(mode), Some(ceiling)) => {
                ceiling.lifted_by(state, mode)
            }
            _ => false,
        };
        if sets_mode && by_person && beyond_ceiling {
            state.mode_ceiling = None;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;
    use crate::ports::{Clock, testing::FixedClock};
    use std::collections::BTreeMap;

    #[test]
    fn seventh_message_is_refused_without_consuming_a_slot_and_recovers_after_window() {
        let mut pairs: BTreeMap<(&str, &str), Vec<i64>> = BTreeMap::new();
        let clock = FixedClock(1_000);
        for _ in 0..limits::AGENT_MESSAGES_PER_WINDOW {
            let sent = pairs.entry(("a", "b")).or_default();
            assert_eq!(message_retry_after(sent, clock.now_ms()), None);
            sent.push(clock.now_ms());
        }
        let sent = pairs.get(&("a", "b")).unwrap();
        assert_eq!(message_retry_after(sent, clock.now_ms()), Some(60));
        assert_eq!(sent.len(), limits::AGENT_MESSAGES_PER_WINDOW);
        assert_eq!(
            message_retry_after(pairs.entry(("b", "a")).or_default(), clock.now_ms()),
            None
        );
        let later = FixedClock(clock.now_ms() + (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1_000);
        let cutoff = later.now_ms() - (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1_000;
        let sent = pairs.get_mut(&("a", "b")).unwrap();
        sent.retain(|time| *time > cutoff);
        assert_eq!(message_retry_after(sent, later.now_ms()), None);
    }
}
