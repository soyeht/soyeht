use super::{Changes, continuation, message_rate, peer, queued_cancel, reset};
use crate::model;
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    pane_binding::require_current,
    ports::StorePort,
    terminal_inbox, text_reduction,
};
use serde_json::{Value, json};
use soyeht_acp::client;
use soyeht_protocol::{
    AgentListItem, AgentListResult, AgentMessageKind, AgentMessageParams, AgentMessageSource, Pane,
    PaneMode, PaneState, PromptItem, PromptOrigin, event, method,
};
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
            | method::PANE_SESSION_RESET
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

/// The `pane.queued` event of a pane. A message another pane sent also names the sender and the
/// recipient, so a client shows it flowing between the two panes (ADR 0188).
pub(crate) fn queued(
    pane: &str,
    state: &super::state::State,
    now_ms: i64,
    sender: Option<(AgentMessageSource, String)>,
) -> Result<(String, Value)> {
    let waiting: Vec<String> = state
        .waiting_messages()
        .map(|prompt| prompt.prompt_id.clone())
        .collect();
    crate::model::pane_queued_from(
        pane,
        waiting.len(),
        waiting,
        state.draft_held(now_ms),
        sender,
    )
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

/// Gives a paused queue back and tells the clients; a queue that is not paused changes nothing.
pub(super) fn resume_queue(pane: &str, state: &mut super::state::State, changes: &mut Changes) {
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
    if state.active.is_some() && !state.queue_paused && !state.only_packages_wait() {
        state.queue_paused = true;
        changes.events.push(super::carried::queue_held(pane));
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
    super::failures::clear_no_signal(pane, &saved.pane.state, &PaneState::Cancelling, changes);
    saved.pane.state = PaneState::Cancelling;
    saved.pane.phrase = "Cancelling agent turn".into();
    changes.outgoing.push(client::cancel(errors::invariant(
        state.session_id.as_deref(),
        "Active prompt has no native session",
    )?));
    super::questions::decide_open_of_ended_turn(store, pane, state, changes, timestamp)?;
    Ok(result)
}

impl Core {
    /// The pane a connection is bound to: an agent pane, or a terminal pane that still runs the
    /// process the connection presented the binding of. `authenticated_scope` checks that when a
    /// request comes in; a request that waited asks here again.
    pub(super) fn agent_sender(&self, connection: &str) -> Result<Pane> {
        let client = self.clients.get(connection);
        if let Some(bound) = client.and_then(|client| client.terminal_instance.as_ref()) {
            require_current(&self.panes, bound)?;
        }
        let sender_id = client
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
    /// terminals (`terminal_foreground`), and so may a message whose recipient may be one of them; a
    /// message from a terminal waits first for a reading of its sender (`sender_line`); a pane with
    /// a process replies once the supervisor has started it. Each can be an offloaded request.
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
        super::sender_line::message(self, connection, params)
    }

    /// Whether the message `params` from `sender` may be for a terminal: what it runs is read first.
    pub(crate) fn may_go_to_terminal(&self, sender: &Pane, params: &Value) -> bool {
        // Parameters that do not parse are for the method to refuse, in its own words.
        let Ok(params) = model::typed_params::<AgentMessageParams>(params) else {
            return false;
        };
        // A reply reaches a pane by the name it had when it asked, whatever ran there last.
        let asked = params.in_reply_to.as_deref();
        let asked = asked.map(|id| self.reply_sender(sender, id));
        let replies = if let Some(Ok(Some(from))) = asked {
            self.open_panes_of(sender)
                .any(|pane| pane.pane_id == from.pane_id && pane.mode == PaneMode::Terminal)
        } else {
            false
        };
        replies || terminal_inbox::may_address(self, sender, &params)
    }

    /// Sends the message of `connection`, whose pane `sender_line` has checked. The terminals are
    /// scanned first when the recipient may be one of them.
    pub(super) fn send_agent_message(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Outcome> {
        let method = method::AGENT_MESSAGE;
        let sender = self.agent_sender(connection)?;
        if !self.may_go_to_terminal(&sender, params) {
            return self
                .agent_peer_method(connection, method, params)
                .map(Outcome::Reply);
        }
        let (connection, params) = (connection.to_owned(), params.clone());
        self.after_foreground(move |core| {
            // The lock was released: the sender's pane may run another process now.
            core.agent_sender(&connection)?;
            // The same request may have been answered on another connection during the scan.
            let answer = match core.repeated_mutation(&connection, method, &params)? {
                Some(answered) => answered,
                None => core.agent_peer_method(&connection, method, &params)?,
            };
            Ok(Outcome::Reply(answer))
        })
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
        let text = peer::message_text(params)?;
        if let Some(result) = self.repeated_mutation(connection, method, params)? {
            return Ok(result);
        }
        let target_id = target_id.as_str();
        let target = self.peer_pane(&sender_id, target_id)?;
        if target.pane.mode == PaneMode::Terminal {
            let request = (connection, method, params);
            return terminal_inbox::accept(self, request, &sender, &target.pane);
        }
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
        let window = message_rate::admit_message(self, &sender_id, target_id)?;
        let message_rate::Window { now_ms, since_ms } = window;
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
            "messageId":peer::message_label(&peer::short_id(&prompt.prompt_id)),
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

    /// The open pane `target_id`, which a message from `sender_id` may be queued for: an agent pane,
    /// or a terminal pane that runs a known harness. A web page and any other terminal are panes a
    /// name or an id can reach, and the reason they cannot take a message is the answer.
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
            PaneMode::Terminal if terminal_inbox::receives(&pane.pane) => Ok(pane.clone()),
            PaneMode::Terminal => Err(errors::not_found(terminal_inbox::refusal(&pane.pane))),
            PaneMode::Editor | PaneMode::Writing => {
                Err(errors::not_found("Target pane is not an agent pane"))
            }
        }
    }

    /// The pane `params` addresses with exactly one of `targetPaneId` and `targetName`, or with
    /// `inReplyTo` alone: the one that sent that message.
    pub(crate) fn peer_target(&self, sender: &Pane, params: &Value) -> Result<String> {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        let unnamed = || errors::invalid("Give exactly one of targetPaneId and targetName");
        match (text("targetPaneId"), text("targetName")) {
            (Some(pane), None) => Ok(pane.to_owned()),
            (None, Some(name)) => self.peer_by_name(sender, name, text("inReplyTo")),
            (None, None) => {
                let id = text("inReplyTo").ok_or_else(unnamed)?;
                let from = self.reply_sender(sender, id)?.ok_or_else(|| {
                    errors::not_found(format!(
                        "Message {} is not known here",
                        text_reduction::name(id)
                    ))
                })?;
                self.open_sender(sender, &from, id)
            }
            _ => Err(unnamed()),
        }
    }

    /// The pane that sent the message `id`, when it still takes one.
    fn open_sender(&self, pane: &Pane, from: &AgentMessageSource, id: &str) -> Result<String> {
        self.peers_of(pane)
            .find(|pane| pane.pane_id == from.pane_id)
            .map(|pane| pane.pane_id.clone())
            .ok_or_else(|| {
                errors::not_found(format!(
                    "The pane that sent {} is no longer open or cannot receive messages",
                    text_reduction::name(id)
                ))
            })
    }

    /// The pane `name` names. A reply (`in_reply_to`, the id of a message `sender` was sent) goes
    /// to the pane that sent that message when `name` is its name now or was then. When that pane is
    /// gone, or the message is no longer known and several panes carry `name`, the reply is refused:
    /// another pane of that name is not the one that asked. Otherwise a name that
    /// exactly one peer (an agent pane, or a terminal pane that runs a known harness) of the
    /// sender's own workspace carries is that pane; when the own workspace has none or several, the
    /// peers of every workspace count, and several are an error that lists them. A name no peer
    /// carries may still be another terminal or a web page, which says why it takes no message.
    fn peer_by_name(&self, sender: &Pane, name: &str, in_reply_to: Option<&str>) -> Result<String> {
        let wanted = text_reduction::folded(name);
        let carries = |pane: &&Pane| text_reduction::folded(&pane.name) == wanted;
        let matches: Vec<&Pane> = self.peers_of(sender).filter(carries).collect();
        if let Some(id) = in_reply_to {
            match self.reply_sender(sender, id)? {
                Some(from) => {
                    let now = self
                        .peers_of(sender)
                        .find(|pane| pane.pane_id == from.pane_id);
                    if text_reduction::folded(&from.name) == wanted
                        || now.is_some_and(|pane| carries(&pane))
                    {
                        return self.open_sender(sender, &from, id);
                    }
                }
                None if matches.len() > 1 => {
                    return Err(errors::invalid(format!(
                        "Message {} is no longer available to identify the sender. {}",
                        text_reduction::name(id),
                        self.ambiguous_name(name, &matches)
                    )));
                }
                None => {}
            }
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
                    Some(pane) => terminal_inbox::refusal(pane).to_owned(),
                    None => format!("No agent pane is named {}", text_reduction::name(name)),
                },
            )),
            (_, several) => Err(errors::invalid(self.ambiguous_name(name, several))),
        }
    }

    /// The sender of the message `id` that `sender` received, if the engine still knows it: one an
    /// agent pane has open, or one stored for a terminal pane.
    fn reply_sender(&self, sender: &Pane, id: &str) -> Result<Option<AgentMessageSource>> {
        if sender.mode == PaneMode::Terminal {
            return terminal_inbox::sender_of(self, sender, id);
        }
        Ok(self.agents.get(&sender.pane_id).and_then(|running| {
            let open: Vec<&PromptItem> = running
                .state
                .queue
                .iter()
                .chain(&running.state.active)
                .collect();
            peer::open_message(&open, id)?.agent_message.clone()
        }))
    }

    /// The panes `sender` may address by name: the other open agent panes and the terminal panes
    /// whose harness takes messages, of every workspace.
    fn peers_of<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
        self.open_panes_of(sender)
            .filter(|pane| pane.mode == PaneMode::Agent || terminal_inbox::receives(pane))
    }

    /// The other open panes a name can reach but that take no message: a terminal with no
    /// harness that does and a web page.
    fn unreceiving_panes<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
        self.open_panes_of(sender).filter(|pane| match pane.mode {
            PaneMode::Terminal => !terminal_inbox::receives(pane),
            _ => pane.mode == PaneMode::Web,
        })
    }

    pub(crate) fn open_panes_of<'a>(&'a self, sender: &'a Pane) -> impl Iterator<Item = &'a Pane> {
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
    /// first, each with its harness and the workspace it is in. A terminal says that it takes a
    /// message, and why when the engine cannot type one there.
    pub(crate) fn peer_listing(&self, sender: &Pane) -> Result<Value> {
        // One read of the store per workspace, not per pane: this runs under the Core lock.
        let mut labels: BTreeMap<&str, String> = BTreeMap::new();
        let mut items: Vec<(bool, String, String, bool, AgentListItem)> = Vec::new();
        for pane in self.open_panes_of(sender) {
            let terminal = pane.terminal_harness.as_ref();
            let harness = match (terminal, self.agents.get(&pane.pane_id)) {
                (Some(harness), _) => harness.name.as_str(),
                (None, Some(running)) => running.state.launch.name.as_str(),
                (None, None) => continue,
            };
            let workspace = labels
                .entry(pane.workspace_id.as_str())
                .or_insert_with(|| self.workspace_label(&pane.workspace_id))
                .clone();
            items.push((
                pane.workspace_id != sender.workspace_id,
                text_reduction::folded(&workspace),
                pane.workspace_id.clone(),
                terminal.is_some(),
                AgentListItem {
                    pane_id: pane.pane_id.clone(),
                    name: text_reduction::name(&pane.name),
                    harness: text_reduction::name(harness),
                    kind: Some(match terminal {
                        Some(_) => AgentMessageKind::Terminal,
                        None => AgentMessageKind::Agent,
                    }),
                    workspace_name: Some(workspace),
                    can_receive: terminal.map(|_| terminal_inbox::receives(pane)),
                    reason: terminal
                        .filter(|_| terminal_inbox::receives(pane))
                        .and_then(|_| terminal_inbox::held(self, pane)),
                },
            ));
        }
        // Stable: the panes of one workspace keep their order, its agents before its terminals.
        items.sort_by(|left, right| {
            (left.0, &left.1, &left.2, left.3).cmp(&(right.0, &right.1, &right.2, right.3))
        });
        model::to_value(&AgentListResult {
            items: items.into_iter().map(|item| item.4).collect(),
        })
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
                let kind = match pane.mode {
                    PaneMode::Terminal => "terminal pane",
                    _ => "pane",
                };
                format!(
                    "{} (workspace {}, {kind} {})",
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
    pub fn close_agent(
        &mut self,
        pane: &str,
        reason: &str,
        user: Option<(&str, &str, &Value)>,
    ) -> Result<Value> {
        let mut prepared = super::closing::prepare(self, pane, reason, false)?;
        prepared.changes.workspace_layout =
            self.prepare_pane_close(&mut prepared.saved, &mut prepared.changes.events)?;
        let mutation = self.commit_agent(
            prepared.saved,
            prepared.state,
            prepared.changes,
            user,
            json!({"paneId":pane}),
        )?;
        if !mutation.repeated {
            let mut processes = vec![self.release_closed_pane(pane)?];
            processes.extend(
                prepared
                    .child_instances
                    .into_iter()
                    .map(crate::panes::PaneProcess::Recorded),
            );
            self.end_processes(processes);
        }
        Ok(mutation.result)
    }

    /// The methods of `handles` but `pane.prompt`, which is `prompt_request`'s.
    pub(crate) fn agent_method(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        let now_ms = self.now_ms();
        let pane = errors::param_str(params, "paneId")?;
        let mut state = self.agent_state(pane)?;
        let mut saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes::default();
        let timestamp = self.timestamp();
        crate::moves::refuse_busy_for(method, &saved.pane)?;
        if let Some(result) = read_agent_state(&self.store, method, params, pane, &state, now_ms)? {
            return Ok(result);
        }
        if state.harness_switch.is_some() {
            return Err(errors::pane_busy("Harness switch is still pending"));
        }
        let mut draft_report = None;
        let result = match method {
            method::PANE_SESSION_RESET => return reset::session_reset(self, connection, params),
            method::PANE_QUEUE_REMOVE => {
                let prompt = errors::param_str(params, "promptId")?;
                // The engine's own package is not the person's to remove, and no client lists it.
                let removed = !continuation::is_package(prompt) && state.remove(prompt)?;
                if removed {
                    changes.events.push(queued(pane, &state, now_ms, None)?);
                    // An interruption holds what waits: with nothing left but the engine's own
                    // package there is nothing to hold, and a pause nobody can see must not
                    // swallow the next message.
                    if state.only_packages_wait() {
                        resume_queue(pane, &mut state, &mut changes);
                    }
                }
                json!({"promptId":prompt,"removed":removed})
            }
            method::PANE_DRAFT => {
                let active = errors::param_bool(params, "active")?;
                let result = json!({"active":active});
                let until = super::draft::next_until(self, connection, pane, active, now_ms);
                if !state.set_draft_until(until, now_ms) {
                    // Nothing a client sees changes: no event, and nothing to store.
                    super::draft::set_client_draft(self, connection, pane, active, now_ms);
                    super::draft::keep_deadline(self, pane, state.draft_until_ms)?;
                    return Ok(result);
                }
                draft_report = Some(active);
                changes.events.push(queued(pane, &state, now_ms, None)?);
                result
            }
            method::PANE_CANCEL => queued_cancel::pane_cancel(
                &self.store,
                &mut state,
                &mut saved,
                &mut changes,
                (now_ms, &timestamp),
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
        let mutation = self.commit_agent(
            saved,
            state,
            changes,
            Some((connection, method, params)),
            result,
        )?;
        if let Some(active) = draft_report
            && !mutation.repeated
        {
            super::draft::set_client_draft(self, connection, pane, active, now_ms);
        }
        Ok(mutation.result)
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
