use crate::errors::{self, Result};
use serde::{Deserialize, Deserializer, Serialize};
use soyeht_acp::{Client, config::Options, session::Initialization};
use soyeht_protocol::{
    AgentCommand, AgentHarnessSwitch, AgentPaneRole, AgentSession, ConfigOperation, ConfigValue,
    HarnessLaunch, PaneQueueListResult, PromptAttachment, PromptItem, PromptOrigin, PromptStatus,
    QueuedPromptSummary, Role, TaskExecutor, ToolStatus, limits,
};
use std::collections::{BTreeMap, VecDeque};
use uuid::Uuid;

use super::early_rows::EarlyRows;

pub(crate) use super::continuation::InternalContinuation;

/// The native session a move placed for a pane, and the move.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MovedSession {
    pub(crate) move_id: String,
    pub(crate) session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HarnessSwitchCheckpoint {
    pub(crate) user: super::pending::UserOperation,
    pub(crate) from_harness: String,
    pub(crate) to_harness: String,
    #[serde(default)]
    pub(crate) to_name: String,
    pub(crate) candidate_instance_key: String,
    pub(crate) previous_queue_paused: bool,
    /// The model and effort the switch asked for, which a switch of an avatar pane records in its
    /// binding when it ends.
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) effort: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RetiredAgentProcess {
    pub(crate) instance_key: String,
    pub(crate) instance_id: String,
    pub(crate) supervisor_id: String,
}

/// A replayed user message held back until it is complete, so the engine's
/// continuation prompt is recognized however the adapter splits it.
#[derive(Debug, Clone)]
pub(crate) struct ReplayedUserMessage {
    pub(crate) message_id: Option<String>,
    pub(crate) text: String,
    /// Set once the message outgrew the prompt and streams as a user turn.
    pub(crate) streaming: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    Initializing,
    ProbeNew,
    ProbeList,
    ProbeLoad,
    ProbeConfig,
    RestartAfterProbe,
    Opening,
    Loading,
    Ready,
    NeedsLogin,
    Recovering,
    Faulted,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Binding(String);

impl std::fmt::Debug for Binding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Binding([redacted])")
    }
}

impl Binding {
    pub(crate) fn generate() -> Result<Self> {
        Ok(Self(crate::auth::token()?))
    }

    pub(crate) fn matches(&self, candidate: &str) -> bool {
        !self.0.is_empty()
            && self.0.len() == candidate.len()
            && crate::auth::same_token(&self.0, candidate)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    pub(crate) fn sha256(&self) -> String {
        crate::auth::token_hash(&self.0)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub(crate) binding: Binding,
    #[serde(default)]
    pub(crate) hook_binding: Binding,
    #[serde(default = "default_mcp_role")]
    pub(crate) mcp_role: Role,
    #[serde(default = "default_true")]
    pub(crate) mcp_enabled: bool,
    /// The pane is its workspace's avatar agent (ADR 0166): its session opens with the avatar's
    /// persona, read from the workspace's binding each time it opens (`agents::persona`).
    #[serde(default)]
    pub(crate) avatar: bool,
    /// The avatar pane's next prompt carries the persona ahead of its own text (`agents::persona`).
    #[serde(default)]
    pub(crate) persona_pending: bool,
    /// The prompt that carries the persona now. The pane owes it until that prompt is answered.
    #[serde(default)]
    pub(crate) persona_carried_by: Option<String>,
    /// The replay of the user message being read, for the persona block in front of it.
    #[serde(skip)]
    pub(crate) persona_replay: Option<super::persona::Replayed>,
    pub launch: HarnessLaunch,
    pub binary_digest: String,
    pub fingerprint: String,
    pub client: Client,
    pub initialized: Option<Initialization>,
    pub phase: Phase,
    /// A prompt-level auth failure survives native session reopen until sign-in or a valid turn.
    #[serde(default)]
    pub auth_required: bool,
    pub session_id: Option<String>,
    pub options: Options,
    /// The slash commands the agent last advertised, served by `pane.commands.list`.
    #[serde(default)]
    pub commands: Vec<AgentCommand>,
    /// The permission mode this pane keeps: the one requested at creation,
    /// then the last one the harness confirmed. Re-applied after a restart or
    /// harness switch when the harness offers the same mode.
    #[serde(default)]
    pub mode: Option<String>,
    /// The mode of the agent that started this pane, above which the pane may not run.
    #[serde(default)]
    pub(crate) mode_ceiling: Option<super::mode_ceiling::ModeCeiling>,
    pub operation: Option<ConfigOperation>,
    #[serde(default)]
    pub operation_timed_out: bool,
    pub operation_user: Option<super::pending::UserOperation>,
    #[serde(deserialize_with = "requestable_options")]
    pub requested_options: BTreeMap<String, ConfigValue>,
    pub initial_option: Option<String>,
    pub initial_config_failed: bool,
    #[serde(skip)]
    pub queue: VecDeque<PromptItem>,
    pub queue_revision: u64,
    /// The prompts written to the transcript before their own turn, with their rows. It replaces
    /// `transcribed_prompts`, a list of the prompts alone, and is read from one too.
    #[serde(default, alias = "transcribed_prompts")]
    pub(crate) early_rows: EarlyRows,
    /// The queued prompts the package of a harness switch gave the new agent, until the turn that
    /// answers the package ends (`agents::carried`).
    #[serde(default)]
    pub(crate) carried: Vec<PromptItem>,
    #[serde(default)]
    pub queue_paused: bool,
    pub active: Option<PromptItem>,
    #[serde(default = "default_true")]
    pub active_output_observed: bool,
    #[serde(default)]
    pub active_silent_since_ms: Option<i64>,
    /// Until when a person's unsent draft holds automatic work (`draft.rs`): not zero from the
    /// begin to the end of a hold that clients were told of. Renewals are not stored.
    pub draft_until_ms: i64,
    pub cancel_at_ms: Option<i64>,
    /// The turn being cancelled is cancelled by the engine because the agent raised its mode
    /// above the ceiling of its pane, not by a person.
    #[serde(default)]
    pub(crate) cancelled_for_ceiling: bool,
    /// When `session/cancel` was last sent for the turn being cancelled: it is sent again while the
    /// turn goes on, since an agent drops a cancel that reaches it before the turn has begun.
    #[serde(default)]
    pub cancel_sent_ms: Option<i64>,
    pub last_update_ms: i64,
    pub acknowledged_offset: u64,
    #[serde(default)]
    pub discard_until_newline: bool,
    pub next_message_seq: u64,
    pub open_messages: BTreeMap<String, u64>,
    /// How the adapter said a tool call ended while its turn was being cancelled, keyed as
    /// `open_messages`, until the turn says how it ended (`tool_outcome`).
    #[serde(default)]
    pub(crate) held_tool_outcomes: BTreeMap<String, ToolStatus>,
    /// Subagent sessions the harness reported, by session ID.
    #[serde(default)]
    pub(crate) subagents: BTreeMap<String, super::subagents::Tracked>,
    /// The tool calls (keyed as `transcript::open_key` keys an open item, by session and ID) that
    /// wait on the pane's subagents, were folded into their rows and have not ended, oldest first.
    /// A later report of one may carry nothing that says it is a wait (codex-acp 2 sends only what
    /// changed), so the key is what recognizes it.
    #[serde(default)]
    pub(crate) folded_waits: VecDeque<String>,
    pub replay_role: Option<String>,
    /// `session/update` notifications that arrived before the answer to `session/new`, which is
    /// what names the session they belong to. They are applied once it arrives (contract 04 §7).
    /// Never persisted: they belong to the process that sent them.
    #[serde(skip)]
    pub(crate) held_updates: Vec<serde_json::Value>,
    /// An update was dropped for want of room in `held_updates` since they were last released,
    /// which is logged once.
    #[serde(skip)]
    pub(crate) held_overflowed: bool,
    pub probe_session_id: Option<String>,
    pub probe_started_ms: Option<i64>,
    pub login_pane_id: Option<String>,
    /// A sign-in terminal whose command exited 0. It stays open until the
    /// restarted agent opens a session, and is kept for review if it does not.
    #[serde(default)]
    pub unconfirmed_login_pane_id: Option<String>,
    /// The sign-in terminal replaces the account of a working session, so a
    /// failed or cancelled attempt leaves the session usable.
    #[serde(default)]
    pub(crate) relogin: bool,
    pub has_finished_turn: bool,
    pub permission_rules: BTreeMap<String, bool>,
    pub terminals: BTreeMap<String, super::terminals::Terminal>,
    #[serde(default)]
    pub(crate) harness_switch: Option<HarnessSwitchCheckpoint>,
    /// Identifies the engine's own continuation prompt without persisting its contents.
    #[serde(default)]
    pub(crate) internal_continuation: Option<InternalContinuation>,
    #[serde(skip)]
    pub(crate) replay_user: Option<ReplayedUserMessage>,
    #[serde(default)]
    pub(crate) retired_processes: Vec<RetiredAgentProcess>,
    /// The session a move placed for the harness to load, until it is known whether the harness
    /// did (contract 26, section 6.2): the tick of the moves reads it.
    #[serde(default)]
    pub(crate) moved_session: Option<MovedSession>,
    #[serde(skip)]
    pub(crate) _clone_probe: super::idle::CloneProbe,
}

impl State {
    /// Forgets the transcript items still being written, and what was held of their tool calls.
    pub(crate) fn forget_open_messages(&mut self) {
        self.open_messages.clear();
        self.held_tool_outcomes.clear();
    }

    /// Forgets the updates held for a session that was never named: the open ended in an error, a
    /// sign-in, a fault or a restart, or a new open begins.
    pub(crate) fn release_held_updates(&mut self) {
        self.held_updates.clear();
        self.held_overflowed = false;
    }

    pub fn new(launch: HarnessLaunch, binary_digest: String, mode: Option<String>) -> Result<Self> {
        Ok(Self {
            binding: Binding::generate()?,
            hook_binding: Binding::generate()?,
            mcp_role: default_mcp_role(),
            mcp_enabled: true,
            avatar: false,
            persona_pending: false,
            persona_carried_by: None,
            persona_replay: None,
            launch,
            binary_digest,
            fingerprint: String::new(),
            client: Client::default(),
            initialized: None,
            phase: Phase::Initializing,
            auth_required: false,
            session_id: None,
            options: Options::default(),
            commands: Vec::new(),
            requested_options: mode
                .iter()
                .map(|mode| {
                    (
                        super::configuration::MODE_KEY.to_owned(),
                        ConfigValue::V0(mode.clone()),
                    )
                })
                .collect(),
            mode,
            mode_ceiling: None,
            operation: None,
            operation_user: None,
            operation_timed_out: false,
            initial_option: None,
            initial_config_failed: false,
            queue: VecDeque::new(),
            queue_revision: 0,
            early_rows: EarlyRows::default(),
            carried: Vec::new(),
            queue_paused: false,
            active: None,
            active_output_observed: true,
            active_silent_since_ms: None,
            draft_until_ms: 0,
            cancel_at_ms: None,
            cancel_sent_ms: None,
            cancelled_for_ceiling: false,
            last_update_ms: 0,
            acknowledged_offset: 0,
            discard_until_newline: false,
            next_message_seq: 0,
            open_messages: BTreeMap::new(),
            held_tool_outcomes: BTreeMap::new(),
            subagents: BTreeMap::new(),
            folded_waits: VecDeque::new(),
            replay_role: None,
            held_updates: Vec::new(),
            held_overflowed: false,
            probe_session_id: None,
            probe_started_ms: None,
            login_pane_id: None,
            unconfirmed_login_pane_id: None,
            relogin: false,
            has_finished_turn: false,
            permission_rules: BTreeMap::new(),
            terminals: BTreeMap::new(),
            harness_switch: None,
            internal_continuation: None,
            replay_user: None,
            retired_processes: Vec::new(),
            moved_session: None,
            _clone_probe: Default::default(),
        })
    }

    pub(crate) fn ensure_binding(&mut self) -> Result<bool> {
        let mut changed = false;
        if self.binding.0.is_empty() {
            self.binding = Binding::generate()?;
            changed = true;
        }
        if self.hook_binding.0.is_empty() {
            self.hook_binding = Binding::generate()?;
            changed = true;
        }
        Ok(changed)
    }

    pub(crate) fn rotate_hook_binding(&mut self) -> Result<()> {
        self.hook_binding = Binding::generate()?;
        Ok(())
    }

    pub(crate) fn disable_mcp(&mut self) {
        self.mcp_enabled = false;
    }

    pub(crate) fn restart_for_task(
        &self,
        launch: HarnessLaunch,
        binary_digest: String,
        preset: &TaskExecutor,
    ) -> Result<Self> {
        let mode = preset.permission_mode.clone().or_else(|| self.mode.clone());
        let mut state = Self::new(launch, binary_digest, mode)?;
        state.binding = self.binding.clone();
        state.mcp_role = self.mcp_role.clone();
        state.mcp_enabled = self.mcp_enabled;
        state.avatar = self.avatar;
        state.mode_ceiling = self.mode_ceiling.clone().map(|mut ceiling| {
            ceiling.reopened();
            ceiling
        });
        state.next_message_seq = self.next_message_seq;
        state.adopt_queue(self);
        // What the engine queued for the session that ends stays behind with it.
        let left: Vec<_> = state
            .queue
            .iter()
            .map(|prompt| prompt.prompt_id.clone())
            .collect();
        for id in left.iter().filter(|id| belongs_to_session(id)) {
            state.remove(id)?;
        }
        state.draft_until_ms = self.draft_until_ms;
        state.retired_processes.clone_from(&self.retired_processes);
        state
            .retired_processes
            .extend(self.terminals.values().filter_map(|t| t.retirement()));
        for (name, value) in [("model", &preset.model), ("effort", &preset.effort)] {
            if let Some(value) = value {
                state
                    .requested_options
                    .insert(name.into(), ConfigValue::V0(value.clone()));
            }
        }
        Ok(state)
    }

    /// Whether options still wait to be applied, or the mode the session runs has yet to be
    /// checked against the ceiling of the agent that started the pane.
    /// A mode the agent moved to by itself is put back only once its turn has ended.
    pub(crate) fn needs_configuration(&self) -> bool {
        !self.requested_options.is_empty()
            || (self.active.is_none()
                && self
                    .mode_ceiling
                    .as_ref()
                    .is_some_and(super::mode_ceiling::ModeCeiling::pending))
    }

    pub fn public(&self, now_ms: i64) -> AgentSession {
        let account = self.account_view();
        AgentSession {
            role: if self.mcp_role == Role::Chief {
                AgentPaneRole::Chief
            } else {
                AgentPaneRole::Worker
            },
            harness: self.launch.id.clone(),
            version: self
                .initialized
                .as_ref()
                .map_or_else(|| self.launch.version.clone(), |i| i.version.clone()),
            fingerprint: self.fingerprint.clone(),
            session_id: self.session_id.clone(),
            options: self.options.values.clone(),
            auth_methods: if self.auth_required || self.phase == Phase::NeedsLogin {
                self.initialized
                    .as_ref()
                    .map(|value| {
                        value
                            .auth_methods
                            .iter()
                            .map(|method| method.public.clone())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            operation: self.operation.clone(),
            queue: self
                .queue
                .iter()
                .map(|p| QueuedPromptSummary {
                    prompt_id: p.prompt_id.clone(),
                    origin: p.origin.clone(),
                    status: p.status.clone(),
                    queued_at: p.queued_at.clone(),
                    generation: p.generation,
                })
                .collect(),
            draft: self.draft_until_ms > now_ms,
            active_prompt_id: self.active.as_ref().map(|p| p.prompt_id.clone()),
            silent_since: self
                .active
                .as_ref()
                .and(self.active_silent_since_ms)
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            queue_paused: Some(self.queue_paused),
            harness_switch: self
                .harness_switch
                .as_ref()
                .map(|checkpoint| AgentHarnessSwitch {
                    from_harness: checkpoint.from_harness.clone(),
                    to_harness: checkpoint.to_harness.clone(),
                }),
            login: account.login,
            reauth_methods: account.reauth_methods,
            can_sign_out: account.can_sign_out,
        }
    }

    pub(super) fn changed_queue(&mut self) -> Result<()> {
        self.queue_revision = self
            .queue_revision
            .checked_add(1)
            .ok_or_else(|| errors::internal("Queue revision exhausted"))?;
        Ok(())
    }

    pub fn enqueue(
        &mut self,
        text: String,
        origin: PromptOrigin,
        at: String,
    ) -> Result<PromptItem> {
        self.enqueue_with_attachments(text, origin, at, None)
    }

    pub fn enqueue_with_attachments(
        &mut self,
        text: String,
        origin: PromptOrigin,
        at: String,
        attachments: Option<Vec<PromptAttachment>>,
    ) -> Result<PromptItem> {
        self.enqueue_identified_with_attachments(
            Uuid::new_v4().to_string(),
            text,
            origin,
            at,
            attachments,
        )
    }

    pub(crate) fn enqueue_identified(
        &mut self,
        prompt_id: String,
        text: String,
        origin: PromptOrigin,
        at: String,
    ) -> Result<PromptItem> {
        self.enqueue_identified_with_attachments(prompt_id, text, origin, at, None)
    }

    fn enqueue_identified_with_attachments(
        &mut self,
        prompt_id: String,
        text: String,
        origin: PromptOrigin,
        at: String,
        attachments: Option<Vec<PromptAttachment>>,
    ) -> Result<PromptItem> {
        if text.is_empty() || text.len() > limits::PROMPT_BYTES {
            return Err(errors::invalid(
                "Prompt must contain 1 to 65536 UTF-8 bytes",
            ));
        }
        if self.queue_is_full() {
            return Err(errors::pane_busy("Prompt queue is full"));
        }
        self.changed_queue()?;
        let prompt = PromptItem {
            prompt_id,
            text,
            origin,
            status: PromptStatus::Queued,
            queued_at: at,
            generation: None,
            attachments,
            agent_message: None,
        };
        self.queue.push_back(prompt.clone());
        self.prioritize_queue();
        Ok(prompt)
    }

    pub(crate) fn enqueue_feedback(
        &mut self,
        prompt_id: String,
        text: String,
        at: String,
    ) -> Result<PromptItem> {
        self.enqueue_identified(prompt_id, text, PromptOrigin::Automatic, at)
    }

    /// Takes over the queue of the state this one replaces, with the record of
    /// which of its prompts the transcript already holds.
    pub(crate) fn adopt_queue(&mut self, from: &State) {
        self.queue = from.queue.clone();
        self.queue_revision = from.queue_revision;
        self.early_rows = from.early_rows.clone();
    }

    pub(crate) fn restore_queue(&mut self, queue: Vec<PromptItem>) {
        self.queue = queue.into();
        self.prioritize_queue();
    }

    pub(super) fn prioritize_queue(&mut self) {
        self.queue.make_contiguous().sort_by_key(prompt_priority);
    }

    pub fn remove(&mut self, id: &str) -> Result<bool> {
        let Some(index) = self.queue.iter().position(|p| p.prompt_id == id) else {
            return Ok(false);
        };
        self.changed_queue()?;
        self.queue.remove(index);
        self.early_rows.forget(id);
        Ok(true)
    }

    /// Whether the session the pane is on is one a move placed and the harness has not loaded
    /// yet: if it cannot, the pane opens a new one from the package (contract 26, section 6.2).
    pub(crate) fn loads_placed_session(&self) -> bool {
        self.phase == Phase::Loading
            && matches!(
                (&self.moved_session, &self.session_id),
                (Some(moved), Some(id)) if moved.session_id == *id
            )
    }

    /// Whether the prompt a move starts its arrival with is next, which a paused queue lets run.
    pub(crate) fn move_prompt_waits(&self) -> bool {
        self.queue
            .front()
            .is_some_and(|prompt| super::continuation::is_move_prompt(&prompt.prompt_id))
    }

    /// Whether a queued prompt is to run with nobody's word: the queue is not paused, or holds
    /// the prompt of a move, which runs whatever the pause.
    pub(crate) fn queued_work(&self) -> bool {
        !self.queue.is_empty() && (!self.queue_paused || self.move_prompt_waits())
    }

    /// The place in the queue of the prompt to take next, `held` while a draft holds the queue.
    pub(super) fn next_index(&self, held: bool) -> Option<usize> {
        if self.queue.iter().any(|p| {
            super::continuation::is_package(&p.prompt_id) || is_task_first_prompt(&p.prompt_id)
        }) {
            // A package or a task's first prompt opens its session: nothing runs before it, so a
            // draft that holds it holds the person's prompts too, until the draft is sent.
            (!held).then_some(0)
        } else {
            self.queue
                .iter()
                .position(|p| p.origin == PromptOrigin::Human)
                .or_else(|| (!held && !self.queue.is_empty()).then_some(0))
        }
    }

    /// The end of a draft hold that keeps everything queued waiting.
    pub(crate) fn held_until(&self, now_ms: i64) -> Option<i64> {
        (self.draft_until_ms > now_ms && self.queued_work() && self.next_index(true).is_none())
            .then_some(self.draft_until_ms)
    }

    /// The driver also checks open requests before taking a prompt. Human
    /// messages take priority; draft presence holds only automatic work.
    pub fn take_next(
        &mut self,
        generation: u32,
        now_ms: i64,
        has_open_requests: bool,
    ) -> Result<Option<PromptItem>> {
        if self.phase != Phase::Ready
            || (self.queue_paused && !self.move_prompt_waits())
            || !self.requested_options.is_empty()
            || self.active.is_some()
            || self.operation.is_some()
            || has_open_requests
            || self.cancel_at_ms.is_some()
        {
            return Ok(None);
        }
        let Some(index) = self.next_index(self.draft_until_ms > now_ms) else {
            return Ok(None);
        };
        self.changed_queue()?;
        let mut prompt = self
            .queue
            .remove(index)
            .ok_or_else(|| errors::internal("Selected prompt disappeared from the queue"))?;
        prompt.generation = Some(generation);
        prompt.status = PromptStatus::Active;
        self.active = Some(prompt.clone());
        Ok(Some(prompt))
    }

    /// The messages that wait. The engine's own packages are none: no client lists, counts or
    /// removes them, and an interruption does not hold a queue for them.
    pub(super) fn waiting_messages(&self) -> impl Iterator<Item = &PromptItem> {
        self.queue
            .iter()
            .filter(|prompt| !super::continuation::is_package(&prompt.prompt_id))
    }

    pub(crate) fn only_packages_wait(&self) -> bool {
        self.waiting_messages().next().is_none()
    }

    pub fn queue_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
        now_ms: i64,
    ) -> Result<PaneQueueListResult> {
        if limit == 0 || limit > limits::PROMPT_QUEUE_COUNT {
            return Err(errors::invalid("Invalid queue page limit"));
        }
        let start = if let Some(cursor) = cursor {
            let (revision, index) = cursor
                .split_once('.')
                .ok_or_else(|| errors::invalid("Invalid queue cursor"))?;
            let revision = revision
                .parse::<u64>()
                .map_err(|_| errors::invalid("Invalid queue revision"))?;
            if revision != self.queue_revision {
                return Err(errors::resync_required(
                    "Queue changed; request the first page",
                ));
            }
            index
                .parse::<usize>()
                .map_err(|_| errors::invalid("Invalid queue position"))?
        } else {
            0
        };
        let waiting: Vec<&PromptItem> = self.waiting_messages().collect();
        if start > waiting.len() {
            return Err(errors::invalid("Queue cursor is out of range"));
        }
        let mut items = Vec::new();
        let mut bytes = 0;
        for item in waiting.iter().copied().skip(start).take(limit) {
            let size = errors::json_bytes(item)?.len() + 1;
            if bytes + size > limits::TRANSCRIPT_PAGE_BYTES - 256 {
                break;
            }
            bytes += size;
            items.push(item.clone());
        }
        let next = start + items.len();
        Ok(PaneQueueListResult {
            items,
            draft: self.draft_until_ms > now_ms,
            next_cursor: (next < waiting.len())
                .then(|| format!("{}.{}", self.queue_revision, next)),
            paused: Some(self.queue_paused),
        })
    }

    /// Whether a native request or update comes from this pane's session or
    /// from a subagent session it reported.
    pub(crate) fn owns_session(&self, session: Option<&str>) -> bool {
        session.is_some_and(|session| {
            self.session_id.as_deref() == Some(session) || self.subagents.contains_key(session)
        })
    }

    pub fn message_sequence(&mut self) -> Result<u64> {
        let next = self.next_message_seq;
        self.next_message_seq = next
            .checked_add(1)
            .ok_or_else(|| errors::internal("Transcript sequence exhausted"))?;
        Ok(next)
    }
}

/// Options a pane can ask its session for. Checkpoints written before native
/// permission modes also carry a `permission` request no session can satisfy;
/// keeping it would hold the prompt queue forever.
const REQUESTABLE_OPTIONS: [&str; 3] = ["model", "effort", super::configuration::MODE_KEY];

fn requestable_options<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, ConfigValue>, D::Error> {
    let mut options = BTreeMap::<String, ConfigValue>::deserialize(deserializer)?;
    options.retain(|key, _| REQUESTABLE_OPTIONS.contains(&key.as_str()));
    Ok(options)
}

fn default_mcp_role() -> Role {
    Role::Agent
}

/// Whether the engine queued the prompt for the work of one session: a loop's tick, a task's
/// prompt or feedback, the package of a lost session and what a move sends after it.
fn belongs_to_session(prompt_id: &str) -> bool {
    ["loop:", "task:", "task-feedback:"]
        .iter()
        .any(|kind| prompt_id.starts_with(kind))
        || super::continuation::is_package(prompt_id)
        || super::continuation::is_move_prompt(prompt_id)
}

fn is_task_first_prompt(prompt_id: &str) -> bool {
    prompt_id.starts_with("task:")
}

fn prompt_priority(item: &PromptItem) -> u8 {
    if super::continuation::is_move_follow_up(&item.prompt_id) {
        // After the package a lost session queues in its place, before every other prompt.
        1
    } else if super::continuation::is_package(&item.prompt_id) {
        0
    } else if is_task_first_prompt(&item.prompt_id) {
        // A claimed task opens its new session as its first prompt (contract 03, R08).
        2
    } else if item.origin == PromptOrigin::Human {
        3
    } else if item.prompt_id.starts_with("task-feedback:") {
        4
    } else {
        5
    }
}

#[cfg(test)]
pub(crate) mod tests;
