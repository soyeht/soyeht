//! The parts of the replica that belong to agents and arrangement: transcripts, permission
//! requests, usage, harnesses, and where a pane that was just split goes.

use crate::{
    Command,
    agent::{self, AgentView},
    layout, new_terminal,
    state::{Connection, Effect, Expected, State, same_panes},
    switch::{HarnessSwitchView, Phase},
};
use serde_json::Value;
use soyeht_protocol::{
    EventName, HarnessInfo, Pane, PaneConfigChangedEvent, PaneHarnessSwitchDoneEvent, PaneMode,
    PanePermissionAnsweredEvent, PanePermissionRequestedEvent, PaneSessionLostEvent,
    PaneSessionResetEvent, PaneSessionStartedEvent, PaneState, PaneUpdateEvent, PermissionRequest,
    UsageChangedEvent, UsageReading, Workspace, WorkspacePaneLayoutAxis,
    WorkspacePaneLayoutEnvelope, WorkspacePaneLayoutNode,
};

impl State {
    pub fn agent(&self, pane_id: &str) -> Option<&AgentView> {
        self.agents.get(pane_id)
    }

    /// The message of an agent's conversation the person is looking at, none at the newest.
    pub fn view_agent_from(&mut self, pane_id: &str, message: Option<&str>) {
        if let Some(view) = self.agents.get_mut(pane_id) {
            view.set_viewing(message);
        }
    }

    /// What an agent asks of the person about a web pane, until it is answered.
    pub fn web_permission(&self, pane_id: &str) -> Option<&PermissionRequest> {
        self.web_permissions.get(pane_id)
    }

    /// The requests agents wait on: permissions and questions. Nothing waits while the engine is
    /// out of reach.
    pub fn attention(&self) -> Vec<crate::attention::Request> {
        if self.connection != Connection::Connected {
            return Vec::new();
        }
        crate::attention::requests(&self.panes, |pane_id| self.agents.get(pane_id))
    }

    /// How many requests agents wait on, in `workspace` or in all of them, as the badges of the rail
    /// and the tabs count them.
    pub fn waiting_requests(&self, workspace: Option<&str>) -> usize {
        if self.connection != Connection::Connected {
            return 0;
        }
        crate::attention::count(&self.panes, |pane_id| self.agents.get(pane_id), workspace)
    }

    /// What the needs-you inbox reads of the panes.
    fn held_for_inbox(&self) -> crate::needs_you::Held<'_> {
        crate::needs_you::Held {
            agents: &self.agents,
            unseen: &self.unseen,
        }
    }

    /// How many panes need the person, as the badge of the needs-you inbox counts them (a request,
    /// a harness that waits in a terminal or a reply nobody has read). Nothing needs them while the
    /// engine is out of reach.
    pub fn needs_you_count(&self) -> usize {
        if self.connection != Connection::Connected {
            return 0;
        }
        crate::needs_you::count(&self.panes, self.held_for_inbox())
    }

    /// The rows of the needs-you inbox, in the order of the workspaces and their panes.
    pub fn needs_you_rows(&self) -> Vec<crate::needs_you::Row> {
        if self.connection != Connection::Connected {
            return Vec::new();
        }
        crate::needs_you::rows(&self.workspaces, &self.panes, self.held_for_inbox())
    }

    /// Whether an agent of `workspace`, or of any, is working: the dot beside the badges.
    pub fn has_working_agent(&self, workspace: Option<&str>) -> bool {
        self.connection == Connection::Connected
            && self
                .agent_panes(workspace)
                .any(|pane| pane.state == PaneState::Working)
    }

    /// Whether an agent of `workspace` is in the middle of a turn, so that the time in its header
    /// must tick. The panes of the other workspaces are not drawn, and every tick draws the whole
    /// window again.
    pub fn has_running_turn(&self, workspace: Option<&str>) -> bool {
        self.agent_panes(workspace)
            .any(|pane| pane.state.is_turn_running())
    }

    /// Whether the clock in the header of a pane that is on screen must tick: an agent of the
    /// selected workspace is in the middle of a turn. Without a workspace there is no pane.
    pub fn shown_turn_running(&self) -> bool {
        self.selected_workspace_id()
            .is_some_and(|workspace| self.has_running_turn(Some(&workspace)))
    }

    /// The message the pane sent or received a moment ago, for its header.
    pub fn message_flow(&self, pane_id: &str) -> Option<&crate::message_flow::Flow> {
        self.message_flows.get(pane_id, std::time::Instant::now())
    }

    /// Drops the messages that ended. True while one is on a header or one has just gone, which is
    /// when the window repaints.
    pub fn settle_message_flows(&mut self) -> bool {
        self.message_flows.settle(std::time::Instant::now())
    }

    fn agent_panes<'a>(&'a self, workspace: Option<&'a str>) -> impl Iterator<Item = &'a Pane> {
        self.panes.iter().filter(move |pane| {
            pane.mode == PaneMode::Agent && workspace.is_none_or(|id| pane.workspace_id == id)
        })
    }

    pub fn usage(&self) -> &[UsageReading] {
        &self.usage
    }

    pub fn harnesses(&self) -> &[HarnessInfo] {
        &self.harnesses
    }

    /// The display name of a harness the engine lists.
    pub fn harness_name(&self, id: &str) -> Option<&str> {
        self.harnesses
            .iter()
            .find(|harness| harness.id == id)
            .map(|harness| harness.name.as_str())
    }

    /// The arrangement to draw for the panes of a workspace that `shows`.
    pub fn layout(
        &self,
        workspace_id: &str,
        shows: impl Fn(&Pane) -> bool,
    ) -> Option<WorkspacePaneLayoutNode> {
        let workspace = self.workspace(workspace_id)?;
        let waiting = self.waiting_for_place(workspace_id);
        let panes: Vec<&Pane> = self
            .panes_of(workspace_id)
            .filter(|pane| shows(pane) && !waiting.contains(&pane.pane_id.as_str()))
            .filter(|pane| {
                // Every editor pane of the workspace shares one slot, which shows the active tab.
                let selected = self.focused_pane().map(|focused| focused.pane_id.as_str());
                self.editors.shows(pane, selected, &self.panes)
            })
            .collect();
        let resolved = layout::resolve(&workspace.layout, &panes, &self.sizing_of(workspace_id))?;
        // A dragged arrangement shows while it still has the panes that are on show.
        match &self.layout_draft {
            Some(draft)
                if draft.workspace_id == workspace_id && same_panes(&draft.tree, &resolved) =>
            {
                Some(draft.tree.clone())
            }
            _ => Some(resolved),
        }
    }

    /// The panes of `workspace_id` that wait to be told whether they are the one a split is
    /// placing: they arrived while a split request had no answer yet.
    fn waiting_for_place(&self, workspace_id: &str) -> Vec<&str> {
        self.expected
            .iter()
            .filter(|expected| {
                expected.workspace_id == workspace_id
                    && expected.split.is_some()
                    && expected.pane_id.is_none()
            })
            .flat_map(|expected| expected.arrivals.iter().map(String::as_str))
            .collect()
    }

    /// A pane arrived: when a split request is still unanswered in its workspace, it may be the
    /// pane that request opened, so it is kept out of the drawing until the answer arrives.
    pub(crate) fn wait_for_answer(&mut self, pane: &Pane) {
        if let Some(expected) = self.expected.iter_mut().find(|expected| {
            expected.workspace_id == pane.workspace_id
                && expected.split.is_some()
                && expected.pane_id.is_none()
        }) {
            expected.arrivals.push(pane.pane_id.clone());
        }
    }

    /// Remembers that the engine was asked (by request `ticket`) to open a pane in a workspace.
    pub fn expect_open(&mut self, ticket: u64, workspace_id: &str) {
        self.expected.push(Expected {
            ticket,
            workspace_id: workspace_id.to_owned(),
            split: None,
            pane_id: None,
            arrivals: Vec::new(),
            start: None,
        });
    }

    /// As [`State::expect_open`], for a pane that goes beside `anchor`. Returns the workspace to
    /// open it in, or `None` when `anchor` is not a pane of this replica.
    pub fn expect_split(
        &mut self,
        ticket: u64,
        anchor: &str,
        axis: WorkspacePaneLayoutAxis,
    ) -> Option<String> {
        let workspace_id = self
            .panes
            .iter()
            .find(|pane| pane.pane_id == anchor)?
            .workspace_id
            .clone();
        self.expect_open(ticket, &workspace_id);
        if let Some(expected) = self.expected.last_mut() {
            expected.split = Some((anchor.to_owned(), axis));
        }
        Some(workspace_id)
    }

    /// The request that opens what a split of `pane_id` makes, as the Mac's `PaneSplitPolicy`
    /// says. In the Web place, which shows web panes alone (`web_place`), a web pane: private if
    /// `pane_id` is, at its address unless that is a project's file shown as a page. Elsewhere a
    /// pane of the same kind (an agent of its harness, else a terminal) in the folder it is in.
    pub fn split_request(
        &self,
        pane_id: &str,
        workspace_id: String,
        web_place: bool,
        ticket: u64,
    ) -> Command {
        let pane = self.pane(pane_id);
        if web_place {
            return Command::OpenWeb {
                workspace_id,
                url: pane
                    .filter(|pane| pane.project_path.is_none())
                    .and_then(|pane| pane.url.clone()),
                incognito: pane.is_some_and(|pane| pane.incognito == Some(true)),
                ticket,
            };
        }
        let harness = pane.and_then(|pane| pane.agent.as_ref().map(|agent| agent.harness.clone()));
        let cwd = pane
            .map(|pane| pane.cwd.clone())
            .filter(|cwd| !cwd.is_empty());
        self.open_pane_request(workspace_id, harness, cwd, ticket)
    }

    /// The request that opens the pane `ticket` waits for: an agent running `harness`, else a
    /// terminal. A pane starts in the folder it is asked for (a split's: that of the pane it
    /// splits), else in the folder of its workspace, as the Mac asks.
    pub fn open_pane_request(
        &self,
        workspace_id: String,
        harness: Option<String>,
        cwd: Option<String>,
        ticket: u64,
    ) -> Command {
        match harness {
            Some(harness) => Command::CreateAgent {
                cwd: self.pane_folder(&workspace_id, cwd),
                workspace_id,
                acknowledged: self.acknowledged_package(&harness),
                harness,
                ticket,
            },
            None => Command::CreateTerminal {
                cwd: self.pane_folder(&workspace_id, cwd),
                workspace_id,
                harness: None,
                ticket,
            },
        }
    }

    /// The request that opens a terminal running `harness` in the folder of `workspace_id`, for
    /// `ticket`; `None`, and nothing is to be created, while [`new_terminal::blocker`] stops it.
    pub fn open_harness_terminal_request(
        &self,
        workspace_id: String,
        harness: String,
        ticket: u64,
    ) -> Option<Command> {
        let cwd = self.pane_folder(&workspace_id, None);
        let directory = cwd.as_deref().unwrap_or_default();
        new_terminal::blocker(self.harnesses(), directory, &harness)
            .is_none()
            .then_some(Command::CreateTerminal {
                workspace_id,
                harness: Some(harness),
                cwd,
                ticket,
            })
    }

    fn pane_folder(&self, workspace_id: &str, cwd: Option<String>) -> Option<String> {
        cwd.or_else(|| {
            self.workspace(workspace_id)
                .map(|workspace| workspace.path.clone())
        })
    }

    /// The engine answered request `ticket` with the pane it opened.
    pub(crate) fn opened(&mut self, ticket: u64, pane_id: String) -> Vec<Effect> {
        let Some(expected) = self
            .expected
            .iter_mut()
            .find(|expected| expected.ticket == ticket)
        else {
            return Vec::new();
        };
        expected.pane_id = Some(pane_id.clone());
        // The notification may have come first: the pane is here already.
        if self.panes.iter().any(|pane| pane.pane_id == pane_id) {
            self.settle(&pane_id)
        } else {
            Vec::new()
        }
    }

    /// `pane_id` is here: when it is the pane a request opened, it takes the keyboard and, for a
    /// split, its place beside the pane it was split from.
    pub(crate) fn settle(&mut self, pane_id: &str) -> Vec<Effect> {
        let Some(at) = self
            .expected
            .iter()
            .position(|expected| expected.pane_id.as_deref() == Some(pane_id))
        else {
            return Vec::new();
        };
        let expected = self.expected.remove(at);
        let mut effects = vec![Effect::FocusPane(pane_id.to_owned())];
        if let Some(start) = &expected.start
            && !start.first_prompt().is_empty()
        {
            effects.push(Effect::Send(Command::Prompt {
                pane_id: pane_id.to_owned(),
                text: start.first_prompt().to_owned(),
                attachments: Vec::new(),
                // The agent's composer is the only place left to keep it if the engine refuses.
                typed: Some(start.first_prompt().to_owned()),
            }));
        }
        let (Some((anchor, axis)), Some(pane)) = (expected.split, self.pane(pane_id).cloned())
        else {
            return effects;
        };
        // The arrangement without the new pane, which the split then places.
        let Some(tree) = self.layout(&expected.workspace_id, |other| other.pane_id != pane_id)
        else {
            return effects;
        };
        // An agent split off a document is its companion, as on the Mac.
        let placed = layout::split_companion(&tree, &anchor, &pane, axis.clone())
            .or_else(|| layout::split_pane(&tree, &anchor, &pane, axis));
        if let Some(placed) = placed {
            effects.push(self.store_layout(&expected.workspace_id, placed));
        }
        effects
    }

    /// The command that stores `tree` as the arrangement of a workspace. The workspace draws it
    /// at once: the engine's echo of the stored layout comes a round trip later, and until then
    /// a new pane would show in the automatic place and a dragged divider would jump back.
    pub(crate) fn store_layout(
        &mut self,
        workspace_id: &str,
        tree: WorkspacePaneLayoutNode,
    ) -> Effect {
        let envelope = layout::envelope(tree);
        if let (Some(workspace), Ok(stored)) = (
            self.workspaces
                .iter_mut()
                .find(|workspace| workspace.workspace_id == workspace_id),
            serde_json::to_value(&envelope),
        ) {
            workspace.layout = stored;
        }
        Effect::StoreLayout {
            workspace_id: workspace_id.to_owned(),
            layout: envelope,
        }
    }

    /// Says so when a stored layout cannot be read: the panes are tiled automatically then, and
    /// the person should know why their arrangement is not shown.
    pub(crate) fn check_layout(&mut self, workspace: &Workspace) {
        if workspace.layout.get("version").is_some()
            && serde_json::from_value::<WorkspacePaneLayoutEnvelope>(workspace.layout.clone())
                .is_err()
        {
            self.report(
                crate::state::problem::kind::LAYOUT_UNREADABLE,
                format!(
                    "The layout of {} could not be read, so its panes are tiled automatically.",
                    workspace.name
                ),
            );
        }
    }

    /// Before a snapshot's panes replace the known ones: a pane whose process changed while the
    /// window was away may have been started over (`pane.session.reset`), and no event will say
    /// so now, so what it holds is replaced by the page read next.
    pub(crate) fn replace_restarted(&mut self, arriving: &[Pane]) {
        for new in arriving {
            let changed = self
                .panes
                .iter()
                .any(|old| old.pane_id == new.pane_id && old.generation != new.generation);
            if changed && let Some(view) = self.agents.get_mut(&new.pane_id) {
                // What was said of the earlier process is not said of the new conversation.
                view.notice = None;
                view.expect_replacement();
            }
        }
    }

    /// After a snapshot: a view for every agent pane, the permission requests the engine lists,
    /// and the loads the views need.
    pub(crate) fn adopt_agents(&mut self, requests: &[Value]) -> Vec<Effect> {
        let ids: Vec<String> = self
            .panes
            .iter()
            .filter(|pane| pane.mode == PaneMode::Agent)
            .map(|pane| pane.pane_id.clone())
            .collect();
        self.agents.retain(|id, _| ids.contains(id));
        // What the engine still waits on is listed again below.
        self.web_permissions.clear();
        let mut effects = vec![
            Effect::LoadUsage,
            Effect::LoadPower,
            Effect::LoadHarnesses,
            Effect::LoadReadiness,
            Effect::LoadSupervisor,
        ];
        self.keep_awake.begin_load();
        // Only an engine that offers avatars is asked for them; one that does not has none.
        if self.avatars.offered() {
            effects.push(Effect::LoadAvatars);
        }
        for id in ids {
            let view = self.agents.entry(id.clone()).or_default();
            view.permission = None;
            // What a followed pane said while the connection was away comes with the read that is
            // queued below: until it lands the view is not current.
            view.expect_read();
            let epoch = view.read_epoch();
            effects.push(Effect::LoadTranscript { pane_id: id, epoch });
        }
        for pane in &self.panes {
            if let Some(view) = self.agents.get_mut(&pane.pane_id) {
                observe_turn(view, pane);
                view.cards.adopt(pane);
                // A switch that was running when the connection began is still running.
                view.harness_switch = pane
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.harness_switch.as_ref())
                    .map(|running| HarnessSwitchView {
                        from: running.from_harness.clone(),
                        to: running.to_harness.clone(),
                        phase: Phase::Switching,
                        reason: None,
                    });
            }
        }
        for entry in requests {
            match entry.get("kind").and_then(Value::as_str) {
                Some("permission") => {}
                Some("elicitation") => {
                    self.adopt_elicitation(entry);
                    continue;
                }
                _ => continue,
            }
            let request = match entry
                .get("request")
                .map(|value| serde_json::from_value::<PermissionRequest>(value.clone()))
            {
                Some(Ok(request)) => request,
                Some(Err(error)) => {
                    self.report(
                        crate::state::problem::kind::PERMISSION_UNREADABLE,
                        format!(
                            "An agent's request for permission could not be read ({error}); answer it from another client."
                        ),
                    );
                    continue;
                }
                None => continue,
            };
            if let Some(view) = self.agents.get_mut(&request.pane_id) {
                view.permission = Some(request);
            } else if self
                .pane(&request.pane_id)
                .is_some_and(|pane| pane.mode == PaneMode::Web)
            {
                self.web_permissions
                    .insert(request.pane_id.clone(), request);
            }
        }
        effects
    }

    /// Events about agents, usage and layout. Unknown names change nothing.
    pub(crate) fn agent_notification(
        &mut self,
        name: EventName,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        Ok(match name {
            EventName::PaneUpdate => {
                // A pane that is not shown is not followed message by message: what it receives
                // comes back in the one reload made when it is shown. Its update is not read.
                if let Some(id) = self.skipped_text(&params).map(str::to_owned) {
                    if let Some(view) = self.agents.get_mut(&id) {
                        view.mark_stale();
                    }
                    return Ok(Vec::new());
                }
                if let Some((pane_id, message)) =
                    agent::message_of(serde_json::from_value::<PaneUpdateEvent>(params)?)
                    && let Some(view) = self.agents.get_mut(&pane_id)
                    && let Err(error) = view.merge(message)
                {
                    self.report(
                        crate::state::problem::kind::TRANSCRIPT_UNREADABLE,
                        error.to_string(),
                    );
                }
                Vec::new()
            }
            // A pane that is not shown is read again when it is shown.
            EventName::PaneTurnEnded => {
                // A reason this build cannot read is still a turn that ended: it leaves a reply.
                let reason = params
                    .get("stopReason")
                    .and_then(|reason| serde_json::from_value(reason.clone()).ok())
                    .unwrap_or(soyeht_protocol::TurnStopReason::EndTurn);
                if let Some(pane_id) = params.get("paneId").and_then(Value::as_str) {
                    self.note_turn_ended(pane_id, &reason);
                }
                self.reload_shown_transcript(&params)
            }
            EventName::PaneHarnessSwitchDone => {
                let event = serde_json::from_value::<PaneHarnessSwitchDoneEvent>(params.clone())?;
                self.record_switch(
                    &event.pane_id,
                    event.from_harness,
                    event.to_harness,
                    Phase::Restarted,
                );
                self.clear_sign_in(&event.pane_id);
                if let Some(view) = self.agents.get_mut(&event.pane_id) {
                    view.notice = None;
                }
                self.reload_transcript(&params)
            }
            EventName::PaneSessionStarted => {
                let event = serde_json::from_value::<PaneSessionStartedEvent>(params.clone())?;
                if let Some(agent) = self.agent_session_mut(&event.pane_id) {
                    agent.options = event.options;
                    agent.operation = None;
                }
                if let Some(view) = self.agents.get_mut(&event.pane_id) {
                    view.notice = None;
                    // The session was loaded again, or started over: the transcript the engine
                    // keeps is the replay, or nothing, so the page read next is the conversation.
                    view.expect_replacement();
                }
                let mut effects = self.reload_transcript(&params);
                effects.push(Effect::LoadHarnesses);
                effects
            }
            EventName::PaneSessionReset => {
                let event = serde_json::from_value::<PaneSessionResetEvent>(params.clone())?;
                if let Some(view) = self.agents.get_mut(&event.pane_id) {
                    view.notice = None;
                    view.clear_conversation();
                }
                self.reload_transcript(&params)
            }
            EventName::PaneConfigChanged => {
                let event = serde_json::from_value::<PaneConfigChangedEvent>(params)?;
                if let Some(agent) = self.agent_session_mut(&event.pane_id) {
                    agent.options = event.options;
                    agent.operation = None;
                }
                Vec::new()
            }
            EventName::PaneSessionLost => {
                let event = serde_json::from_value::<PaneSessionLostEvent>(params)?;
                self.set_notice(&event.pane_id, event.reason);
                Vec::new()
            }
            EventName::PanePermissionRequested => self.permission_requested(params)?,
            EventName::PanePermissionAnswered => self.permission_answered(params)?,
            EventName::UsageChanged => {
                self.record_usage(serde_json::from_value(params)?);
                Vec::new()
            }
            EventName::LoopTick | EventName::LoopStopped => self.loop_notification(name, params)?,
            EventName::TaskCreated
            | EventName::TaskPhraseChanged
            | EventName::TaskCommented
            | EventName::TaskSubitemChanged
            | EventName::TaskMoved
            | EventName::TaskClaimed
            | EventName::TaskReleased
            | EventName::TaskBlocked
            | EventName::TaskUnblocked
            | EventName::TaskUpdated
            | EventName::AttentionChanged => self.task_notification(name, params)?,
            _ => self.card_notification(name, params)?,
        })
    }

    fn permission_requested(&mut self, params: Value) -> serde_json::Result<Vec<Effect>> {
        let event = serde_json::from_value::<PanePermissionRequestedEvent>(params)?;
        let request = PermissionRequest {
            request_id: event.request_id,
            pane_id: event.pane_id.clone(),
            generation: event.generation,
            prompt_id: event.prompt_id,
            title: event.title,
            detail: event.detail,
            presentation: event.presentation,
            options: event.options,
            expires_at: event.expires_at,
            kind: event.kind,
            domain: event.domain,
        };
        if let Some(view) = self.agents.get_mut(&event.pane_id) {
            view.permission = Some(request);
        } else if self
            .pane(&event.pane_id)
            .is_some_and(|pane| pane.mode == PaneMode::Web)
        {
            self.web_permissions.insert(event.pane_id, request);
        }
        Ok(Vec::new())
    }

    fn permission_answered(&mut self, params: Value) -> serde_json::Result<Vec<Effect>> {
        let event = serde_json::from_value::<PanePermissionAnsweredEvent>(params)?;
        if let Some(view) = self.agents.get_mut(&event.pane_id)
            && view
                .permission
                .as_ref()
                .is_some_and(|request| request.request_id == event.request_id)
        {
            view.permission = None;
        }
        if self
            .web_permissions
            .get(&event.pane_id)
            .is_some_and(|request| request.request_id == event.request_id)
        {
            self.web_permissions.remove(&event.pane_id);
        }
        Ok(Vec::new())
    }

    /// The turn that ended is read now when the pane is shown, and when it is shown otherwise.
    fn reload_shown_transcript(&mut self, params: &Value) -> Vec<Effect> {
        let view = params
            .get("paneId")
            .and_then(Value::as_str)
            .and_then(|id| self.agents.get_mut(id));
        match view {
            Some(view) if !view.is_shown() => {
                view.mark_stale();
                Vec::new()
            }
            _ => self.reload_transcript(params),
        }
    }

    /// The pane an update names, when the update is the growing text of a reply or a thought of
    /// an agent that no workspace shows: the reload when it is shown brings that text.
    pub(crate) fn skipped_text<'a>(&self, params: &'a Value) -> Option<&'a str> {
        if !agent::is_growing_text(params) {
            return None;
        }
        let id = params.get("paneId")?.as_str()?;
        self.agents
            .get(id)
            .filter(|view| !view.is_shown())
            .map(|_| id)
    }

    /// The read of the newest page of `pane_id` failed or was lost (a request refused, no answer, a
    /// connection that went): when something follows the pane it is asked for again, a few times.
    pub(crate) fn transcript_failed(&mut self, pane_id: &str) -> Vec<Effect> {
        if self
            .agents
            .get_mut(pane_id)
            .is_some_and(AgentView::retry_read)
        {
            return vec![self.load_transcript(pane_id)];
        }
        Vec::new()
    }

    /// The command that reads the newest page of a pane that is shown again with less than a page
    /// held, once each time it is shown.
    pub fn refill_transcript(&mut self, pane_id: &str) -> Option<Command> {
        let view = self.agents.get_mut(pane_id)?;
        let epoch = view.read_epoch();
        view.take_refill().then(|| Command::LoadTranscript {
            pane_id: pane_id.to_owned(),
            epoch,
        })
    }

    /// The request for the newest page of `pane_id`, stamped with the epoch of its read now.
    pub(crate) fn load_transcript(&self, pane_id: &str) -> Effect {
        Effect::LoadTranscript {
            pane_id: pane_id.to_owned(),
            epoch: self.agents.get(pane_id).map_or(0, AgentView::read_epoch),
        }
    }

    /// The engine took the reset this device asked for: the conversation is read again, and the
    /// page replaces what is held.
    pub(crate) fn conversation_started_over(&mut self, pane_id: &str) -> Vec<Effect> {
        let Some(view) = self.agents.get_mut(pane_id) else {
            return Vec::new();
        };
        view.expect_replacement();
        vec![self.load_transcript(pane_id)]
    }

    pub(crate) fn reload_transcript(&self, params: &Value) -> Vec<Effect> {
        params
            .get("paneId")
            .and_then(Value::as_str)
            .filter(|id| self.agents.contains_key(*id))
            .map(|id| vec![self.load_transcript(id)])
            .unwrap_or_default()
    }

    pub(crate) fn agent_session_mut(
        &mut self,
        pane_id: &str,
    ) -> Option<&mut soyeht_protocol::AgentSession> {
        self.panes
            .iter_mut()
            .find(|pane| pane.pane_id == pane_id)?
            .agent
            .as_mut()
    }

    /// Says why an agent's session is not usable.
    pub(crate) fn set_notice(&mut self, pane_id: &str, reason: String) {
        if let Some(view) = self.agents.get_mut(pane_id) {
            view.notice = Some(reason);
        }
    }

    fn record_usage(&mut self, event: UsageChangedEvent) {
        let reading = UsageReading {
            provider: event.provider,
            state: event.state,
            unavailable_reason: event.unavailable_reason,
            primary: event.primary,
            secondary: event.secondary,
            activity: event.activity,
            source: event.source,
            fetched_at: event.fetched_at,
        };
        match self
            .usage
            .iter_mut()
            .find(|known| known.provider == reading.provider)
        {
            Some(known) => *known = reading,
            None => self.usage.push(reading),
        }
    }
}

/// Tells an agent's clock which prompt its pane is answering.
pub(crate) fn observe_turn(view: &mut AgentView, pane: &Pane) {
    let prompt = pane
        .agent
        .as_ref()
        .and_then(|agent| agent.active_prompt_id.as_deref());
    view.turn.observe(prompt, std::time::Instant::now());
}

#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod tests;
