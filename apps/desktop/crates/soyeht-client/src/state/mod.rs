//! The client's replica of the engine: workspaces, panes, selection and one screen per
//! terminal pane. It is a plain value that applies [`Event`]s, so every rule here is testable
//! without a window or a connection.

use crate::{
    agent::AgentView,
    avatars::Avatars,
    catalogue::Catalogue,
    editor::Editors,
    event::Event,
    new_agent::NewAgent,
    pairing::Pairing,
    preferences::Preferences,
    screen::TerminalScreen,
    snapshot::{Snapshot, offers},
    trust::Trusts,
    writing::Writings,
};
use serde_json::Value;
use soyeht_protocol::{
    AgentCommand, AttentionItem, EngineCapability, EngineReadinessResult, EventName,
    HarnessEnvironmentIssue, HarnessInfo, LoopConfig, Pane, PaneClosedEvent, PaneCreatedEvent,
    PaneUpdatedEvent, ProjectTrustChangedEvent, SkillsListResult, Task, TaskShowResult,
    UsageReading, WebAgentDrivingEvent, WebNavigatedEvent, Workspace, WorkspaceClosedEvent,
    WorkspaceCreatedEvent, WorkspaceLayoutUpdatedEvent, WorkspacePaneLayoutAxis,
    WorkspaceRenamedEvent,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    /// No engine answered, and the window is starting one.
    Starting,
    Connected,
    Disconnected(String),
}

impl Connection {
    /// No engine answers and none is being started: the person has to start it.
    pub fn engine_down(&self) -> bool {
        matches!(self, Self::Disconnected(_))
    }
}

/// A pane the person asked to open, until it arrives: named by the ticket of the request, so a
/// pane that someone else opens is never mistaken for it. A split also says which pane the new
/// one goes beside.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Expected {
    pub(crate) ticket: u64,
    pub(crate) workspace_id: String,
    pub(crate) split: Option<(String, WorkspacePaneLayoutAxis)>,
    /// Whether this request opens a web pane.
    pub(crate) web: bool,
    /// Known once the engine has answered the request.
    pub(crate) pane_id: Option<String>,
    /// Panes of the workspace that arrived before the answer named the pane: one of them is
    /// the new pane, and until the answer says which, none of them is drawn (a split pane
    /// must never show in the automatic place first and then move).
    pub(crate) arrivals: Vec<String>,
    /// The agent started from the first-run form, whose first message goes once its pane is here.
    pub(crate) start: Option<NewAgent>,
    /// The value of `pending.moves` when the request was made.
    pub(crate) asked_at: u64,
}

pub struct State {
    pub connection: Connection,
    /// The failure line; set only through [`State::report`], so each one is also logged.
    pub(crate) problem: Option<String>,
    /// Whether that line is the editor's, about text of the person's (`State::request_failed`).
    pub(crate) editor_line: bool,
    /// The files that line names as gone with their text (`State::report_lost`).
    pub(crate) lost: Vec<String>,
    /// What the weights of an arrangement, and the stage, are measured with, by whether the
    /// project panel of an editor is shown; the window sets it.
    sizing: fn(bool) -> crate::layout::Sizing,
    /// The workspaces whose editors have their project panel folded away.
    hidden_panels: HashSet<String>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) panes: Vec<Pane>,
    selected_workspace: Option<String>,
    focused_pane: Option<String>,
    /// The pane last focused in each workspace (`returns`).
    left_panes: HashMap<String, String>,
    screens: HashMap<String, TerminalScreen>,
    /// The natural `(rows, cols)` this window last settled for each terminal on this connection.
    pub(super) announced_sizes: HashMap<String, (u16, u16)>,
    gaps: HashSet<String>,
    pub(crate) agents: HashMap<String, AgentView>,
    /// What the person has not seen of each pane's last turn, and the panes the window draws
    /// (`unseen`).
    pub(crate) unseen: HashMap<String, crate::needs_you::Unseen>,
    in_view: InView<'static>,
    /// The message each pane sent or received a moment ago, for its header.
    pub(crate) message_flows: crate::message_flow::MessageFlows,
    /// The question an agent put to the person about a web pane (may it use the signed-in
    /// session of this site?), by pane: a web pane has no agent view to hold it.
    pub(crate) web_permissions: HashMap<String, soyeht_protocol::PermissionRequest>,
    /// The web panes the engine has said an agent drove since this client started. A snapshot
    /// says nothing of it, so it outlives one.
    pub(crate) agent_driven: HashSet<String>,
    /// The web panes an agent drives now, each with the site the engine named.
    pub(crate) agent_driving: HashMap<String, Option<String>>,
    /// The loop of each pane that has one.
    pub(crate) loops: HashMap<String, LoopConfig>,
    /// The tasks of every workspace, in the order they arrived.
    pub(crate) tasks: Vec<Task>,
    /// The detail of each task the person opened, by workspace and task id.
    pub(crate) task_details: HashMap<(String, String), TaskShowResult>,
    /// The panes of the race tasks being cancelled, which close once the engine says so
    /// (`race`): the workspace and task, and the pane.
    pub(crate) race_closing: HashMap<(String, String), String>,
    /// What needs the person's attention, by workspace.
    pub(crate) attention: HashMap<String, Vec<AttentionItem>>,
    pub(crate) usage: Vec<UsageReading>,
    /// The avatar library and the avatar each workspace has.
    pub(crate) avatars: Avatars,
    /// Whether the engine offers `folder.list`; none until it has sent its capabilities.
    pub(crate) lists_folders: Option<bool>,
    /// The avatar screen of a workspace, while it is open.
    pub(crate) avatar_sheet: Option<crate::avatar_settings::Sheet>,
    /// What the engine says making a face needs: the image providers and the face models.
    pub(crate) avatar_face: avatar_face::FaceReplica,
    pub(crate) harnesses: Vec<HarnessInfo>,
    /// The engine has answered the request for the harnesses at least once.
    pub(crate) harnesses_loaded: bool,
    /// What became of the last read of the harnesses, and the engine's trouble with the
    /// machine's environment in the last one that arrived.
    pub(crate) harness_reads: crate::account_events::HarnessReads,
    pub(crate) harness_environment_issue: Option<HarnessEnvironmentIssue>,
    pub(crate) catalogues: HashMap<String, Catalogue>,
    /// Why the models of a harness could not be read, until they are.
    pub(crate) catalogue_failures: HashMap<String, String>,
    pub(crate) preferences: Preferences,
    /// The skills listed so far, by workspace; the empty key holds the user's alone.
    pub(crate) skills: HashMap<String, SkillsListResult>,
    /// The commands each agent pane's harness advertised.
    pub(crate) commands: HashMap<String, Vec<AgentCommand>>,
    pub(crate) readiness: Option<EngineReadinessResult>,
    /// The files open in editor panes, the tabs and the project trees.
    pub editors: Editors,
    /// The documents open in writing panes and the lists of the sections.
    pub writings: Writings,
    /// Whether the person trusts the folder of each workspace, and which questions they put off.
    trust: Trusts,
    /// The pairing sheet, the requests that come in on its window and the paired devices.
    pub pairing: Pairing,
    /// What the engine says about keeping this computer awake for the agents.
    pub keep_awake: crate::keep_awake::KeepAwake,
    /// The moves of this engine's sessions that are not final, and the phase of the one that runs.
    pub(crate) moves: moves::Moves,
    pub(crate) expected: Vec<Expected>,
    /// The arrangement a divider is being dragged to, shown in place of the stored one.
    pub(crate) layout_draft: Option<layout_draft::LayoutDraft>,
    /// The layout of each workspace as the engine last sent it: what comes back when the engine
    /// refuses the one that was drawn at once.
    pub(crate) confirmed_layouts: HashMap<String, Value>,
    /// The agents to start in workspaces the engine has not made yet, by the ticket of the
    /// request that makes the workspace.
    pub(crate) starts: HashMap<u64, NewAgent>,
    /// The agent the person asked for that could not start, until the window takes it back to
    /// its form: what they typed is not lost.
    failed_start: Option<NewAgent>,
    /// The messages the engine did not take, until the window puts them back in their composers.
    pub(crate) returned_prompts: Vec<crate::composer::ReturnedPrompt>,
    /// Panes closed since the last snapshot. The engine may still announce one more update
    /// about a pane as it closes; it must not bring the pane back.
    closed: HashSet<String>,
    /// Terminal-message capability, in-flight Paste/Dismiss calls, and per-pane strip failures.
    pub(crate) terminal_messages: crate::terminal_messages::Track,
    pub(crate) pending: returns::Pending,
}

impl Default for State {
    fn default() -> Self {
        Self {
            connection: Connection::Connecting,
            problem: None,
            editor_line: false,
            lost: Vec::new(),
            sizing: |_| crate::layout::Sizing::default(),
            hidden_panels: HashSet::new(),
            workspaces: Vec::new(),
            panes: Vec::new(),
            selected_workspace: None,
            focused_pane: None,
            left_panes: HashMap::new(),
            screens: HashMap::new(),
            announced_sizes: HashMap::new(),
            gaps: HashSet::new(),
            agents: HashMap::new(),
            unseen: HashMap::new(),
            in_view: InView::default(),
            message_flows: crate::message_flow::MessageFlows::default(),
            web_permissions: HashMap::new(),
            agent_driven: HashSet::new(),
            agent_driving: HashMap::new(),
            loops: HashMap::new(),
            tasks: Vec::new(),
            task_details: HashMap::new(),
            race_closing: HashMap::new(),
            attention: HashMap::new(),
            usage: Vec::new(),
            avatars: Avatars::default(),
            lists_folders: None,
            avatar_sheet: None,
            avatar_face: avatar_face::FaceReplica::default(),
            harnesses: Vec::new(),
            harnesses_loaded: false,
            harness_reads: Default::default(),
            harness_environment_issue: None,
            catalogues: HashMap::new(),
            catalogue_failures: HashMap::new(),
            preferences: Preferences::default(),
            skills: HashMap::new(),
            commands: HashMap::new(),
            readiness: None,
            editors: Editors::default(),
            writings: Writings::default(),
            trust: Trusts::default(),
            pairing: Pairing::default(),
            keep_awake: crate::keep_awake::KeepAwake::default(),
            moves: moves::Moves::default(),
            expected: Vec::new(),
            layout_draft: None,
            confirmed_layouts: HashMap::new(),
            starts: HashMap::new(),
            failed_start: None,
            returned_prompts: Vec::new(),
            closed: HashSet::new(),
            terminal_messages: crate::terminal_messages::Track::default(),
            pending: returns::Pending::default(),
        }
    }
}

impl State {
    /// The state measuring its arrangements with `sizing`, which says what a workspace needs
    /// with its editors' project panel shown (`true`) or folded away.
    pub fn with_sizing(mut self, sizing: fn(bool) -> crate::layout::Sizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// What the arrangement of a workspace is measured with: the one place that says so, for the
    /// weights of its arrangement and for the stage that draws it.
    pub fn sizing_of(&self, workspace_id: &str) -> crate::layout::Sizing {
        (self.sizing)(!self.hidden_panels.contains(workspace_id))
    }

    /// Whether the editors of a workspace have their project panel folded away.
    pub fn project_panel_hidden(&self, workspace_id: &str) -> bool {
        self.hidden_panels.contains(workspace_id)
    }

    /// Folds the project panel of a workspace's editors away, or shows it again.
    pub fn toggle_project_panel(&mut self, workspace_id: &str) {
        if !self.hidden_panels.remove(workspace_id) {
            self.hidden_panels.insert(workspace_id.to_owned());
        }
    }

    /// Forgets the panels of workspaces that are gone.
    pub fn forget_closed_panels(&mut self) {
        let open: HashSet<&str> = self
            .workspaces
            .iter()
            .map(|workspace| workspace.workspace_id.as_str())
            .collect();
        self.hidden_panels.retain(|id| open.contains(id.as_str()));
    }

    /// Whether the engine lists the folders of its machine (`folder.list`); none while it has not
    /// said.
    pub fn lists_folders(&self) -> Option<bool> {
        self.lists_folders
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn panes_of<'a>(&'a self, workspace_id: &'a str) -> impl Iterator<Item = &'a Pane> {
        self.panes
            .iter()
            .filter(move |pane| pane.workspace_id == workspace_id)
    }

    pub fn workspace(&self, workspace_id: &str) -> Option<&Workspace> {
        self.workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
    }

    /// The engine is not running and the window is not starting one.
    pub fn engine_down(&self) -> bool {
        self.connection.engine_down()
    }

    pub fn selected_workspace(&self) -> Option<&Workspace> {
        self.workspace(self.selected_workspace.as_deref()?)
    }

    pub fn pane(&self, pane_id: &str) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.pane_id == pane_id)
    }

    pub fn focused_pane(&self) -> Option<&Pane> {
        self.pane(self.focused_pane.as_deref()?)
    }

    /// The id of the selected workspace.
    pub fn selected_workspace_id(&self) -> Option<String> {
        self.selected_workspace()
            .map(|workspace| workspace.workspace_id.clone())
    }

    pub fn screen(&self, pane_id: &str) -> Option<&TerminalScreen> {
        self.screens.get(pane_id)
    }

    /// The screen of a pane a view is about to show: a replay that waited for it is drawn now
    /// (ADR 0224).
    pub fn shown_screen(&mut self, pane_id: &str) -> Option<&TerminalScreen> {
        let screen = self.screens.get_mut(pane_id)?;
        screen.draw_whole_replay();
        Some(screen)
    }

    /// Draws the history of one pane nobody looks at, if more of it waits than may. Called once in
    /// each turn of the loop that applies events, so that the loop is held for one history at most.
    pub fn draw_one_overdue_history(&mut self) {
        let overdue = self.screens.values_mut().find(|screen| screen.is_overdue());
        if let Some(screen) = overdue {
            screen.draw_overdue();
        }
    }

    pub fn screen_mut(&mut self, pane_id: &str) -> Option<&mut TerminalScreen> {
        self.screens.get_mut(pane_id)
    }

    /// True after the engine skipped output it no longer retains.
    pub fn has_gap(&self, pane_id: &str) -> bool {
        self.gaps.contains(pane_id)
    }

    /// Whether applying `event` can change what the window draws. Terminal output cannot while its
    /// pane is in a workspace that is not the selected one: the replica of its screen keeps up
    /// with the output, and the pane draws that replica when its workspace is selected. Nor can
    /// the update of a message of an agent that is not shown; the open needs-you picker, which has a
    /// line of it, is the window's to know.
    pub fn changes_view(&self, event: &Event) -> bool {
        match event {
            Event::Terminal(output) => {
                let selected = self.selected_workspace.as_deref();
                self.panes
                    .iter()
                    .find(|pane| pane.pane_id == output.pane_id())
                    .is_some_and(|pane| selected == Some(pane.workspace_id.as_str()))
            }
            // The messages of an agent that is not shown are read when it is.
            Event::Notification {
                name: EventName::PaneUpdate,
                params,
            } => !params
                .get("paneId")
                .and_then(Value::as_str)
                .and_then(|id| self.agents.get(id))
                .is_some_and(|view| !view.is_shown()),
            Event::PromptTaken { .. } | Event::RemovalFailed { .. } => false,
            _ => true,
        }
    }

    /// The connection ended: a request in flight is lost with it.
    fn disconnected(&mut self, reason: String) -> Vec<Effect> {
        self.connection = Connection::Disconnected(reason);
        self.forget_requests();
        // A cancel in flight is lost with the connection, and so is the pane it would close.
        self.race_closing.clear();
        let effects = self.editors.connection_lost();
        self.trust.connection_lost();
        self.pairing.connection_lost();
        self.keep_awake.disconnected();
        self.terminal_messages.disconnected();
        self.avatar_disconnected();
        effects
    }

    pub fn apply(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Connected(snapshot) => {
                self.connection = Connection::Connected;
                self.problem = None;
                self.adopt(snapshot)
            }
            Event::Disconnected(reason) => self.disconnected(reason),
            Event::Starting => {
                self.connection = Connection::Starting;
                Vec::new()
            }
            // Why a machine's route ended is shown where machines are listed (contract 22, F4).
            Event::RouteEnded(_) | Event::Held(_) | Event::Machine(_) => Vec::new(),
            Event::FolderListed { .. } | Event::FolderListFailed { .. } => Vec::new(),
            Event::Notification { name, params } => self.notify(name, params),
            Event::Terminal(output) => {
                self.terminal_output(output);
                Vec::new()
            }
            Event::Problem { cause, message } => self.request_failed(&cause, message),
            event @ Event::Transcript { .. } => self.transcript_page(event),
            Event::ConversationStartedOver { pane_id } => self.conversation_started_over(&pane_id),
            event @ (Event::Task(_) | Event::TaskMoveFailed { .. } | Event::TaskPane { .. }) => {
                self.task_event(event)
            }
            Event::LoopSet {
                pane_id, config, ..
            } => {
                self.set_loop(pane_id, config);
                Vec::new()
            }
            Event::Queue {
                pane_id,
                items,
                paused,
            } => {
                self.apply_queue(&pane_id, items, paused);
                Vec::new()
            }
            Event::Opened { ticket, pane_id } => self.opened(ticket, pane_id),
            Event::WorkspaceOpened { ticket, workspace } => {
                self.workspace_opened(ticket, workspace)
            }
            Event::PromptReturned(returned) => self.return_prompt(returned),
            // For the avatar's conversation or an open form, which the window tells.
            Event::PromptTaken { .. }
            | Event::RemovalFailed { .. }
            | Event::SkillCreated { .. }
            | Event::TaskCommented { .. }
            | Event::WebNavigateFailed { .. } => Vec::new(),
            Event::OpenFailed { ticket } => {
                self.fail_request(ticket);
                Vec::new()
            }
            Event::SwitchRefused {
                pane_id,
                cause,
                reason,
            } => {
                self.switch_refused(&pane_id, &cause, reason);
                Vec::new()
            }
            event @ Event::TerminalMessageCall { .. } => self.terminal_message_call(event),
            Event::TranscriptFailed { pane_id } => self.transcript_failed(&pane_id),
            Event::LayoutRejected { workspace_id } => {
                self.restore_confirmed_layout(&workspace_id);
                Vec::new()
            }
            Event::Usage(readings) => {
                self.usage = readings;
                Vec::new()
            }
            Event::Avatars(list) => self.adopt_avatar_list(list),
            Event::AvatarPackage(report) => self.package_arrived(&report),
            Event::AvatarPackagesKeptElsewhere => Vec::new(),
            Event::Harnesses(items, environment_issue) => {
                self.harnesses_read(items, environment_issue);
                Vec::new()
            }
            Event::HarnessesFailed => self.harness_read_failed(),
            Event::Catalogue { harness, catalogue } => self.catalogue_read(harness, Ok(catalogue)),
            Event::CatalogueFailed { harness, reason } => self.catalogue_read(harness, Err(reason)),
            Event::Skills {
                workspace_id,
                listing,
            } => {
                self.skills_listed(workspace_id, listing);
                Vec::new()
            }
            Event::PaneCommands { pane_id, items } => {
                self.commands_listed(pane_id, items);
                Vec::new()
            }
            Event::Supervisor { connected, .. } => self.supervisor_link(connected),
            Event::Readiness(readiness) => {
                self.readiness = Some(readiness);
                Vec::new()
            }
            Event::Preferences(preferences) => {
                self.preferences = preferences;
                Vec::new()
            }
            Event::Editor(event) => self.editor_event(event),
            Event::Writing(event) => self.writing_event(event),
            Event::Pairing(event) => {
                self.pairing.apply(event);
                Vec::new()
            }
            Event::KeepAwake(event) => {
                self.keep_awake.apply(event);
                Vec::new()
            }
            Event::Avatar(event) => self.avatar_event(event),
            event @ (Event::ProjectTrust { .. } | Event::ProjectTrustFailed { .. }) => {
                self.trust_event(event)
            }
        }
    }

    /// A page of an agent's transcript arrived.
    fn transcript_page(&mut self, page: Event) -> Vec<Effect> {
        let Event::Transcript {
            pane_id,
            items,
            next_cursor,
            newest,
            epoch,
        } = page
        else {
            return Vec::new();
        };
        if let Some(view) = self.agents.get_mut(&pane_id)
            && let Err(error) = view.merge_transcript(items, next_cursor, newest, epoch)
        {
            self.report(problem::kind::TRANSCRIPT_UNREADABLE, error.to_string());
        }
        Vec::new()
    }

    fn adopt(&mut self, snapshot: Snapshot) -> Vec<Effect> {
        for workspace in &snapshot.workspaces {
            self.check_layout(workspace);
            self.confirm_layout(workspace);
        }
        let neighbour = self.neighbour_of_a_workspace_gone(&snapshot.workspaces);
        self.workspaces = snapshot.workspaces;
        let open = |ws: &str| self.workspaces.iter().any(|w| w.workspace_id == ws);
        self.race_closing.retain(|(ws, _), _| open(ws));
        self.confirmed_layouts.retain(|ws, _| open(ws));
        self.replace_restarted(&snapshot.panes);
        self.panes = snapshot.panes;
        self.forget_unlisted_returns();
        // An "off" sent while this client was away is lost, and nothing replays what drives on
        // connect: the next command's "on" sets it again.
        self.agent_driving.clear();
        self.adopt_unseen();
        self.forget_requests();
        self.screens.retain(|id, _| {
            self.panes
                .iter()
                .any(|pane| is_terminal(pane) && pane.pane_id == *id)
        });
        self.announced_sizes.clear();
        self.gaps.clear();
        self.closed.clear();
        let mut effects = Vec::new();
        for pane in self.panes.iter().filter(|pane| is_terminal(pane)) {
            let (rows, cols) = panes::pane_grid(pane);
            self.screens
                .entry(pane.pane_id.clone())
                .and_modify(|screen| screen.resize(rows, cols))
                .or_insert_with(|| screen_for(pane));
            effects.push(Effect::SubscribeTerminal(pane.pane_id.clone()));
        }
        self.lists_folders = Some(offers(&snapshot.capabilities, EngineCapability::FolderList));
        let offered = offers(&snapshot.capabilities, EngineCapability::TerminalMessages);
        self.terminal_messages.adopt(offered);
        self.avatars.note_capabilities(&snapshot.capabilities);
        effects.extend(self.adopt_avatar_settings());
        effects.extend(self.adopt_agents(&snapshot.requests));
        effects.extend(self.adopt_pairing(
            &snapshot.capabilities,
            &snapshot.devices,
            &snapshot.requests,
        ));
        effects.extend(self.adopt_slash_sources());
        self.adopt_loops(&snapshot.loops);
        self.adopt_moves(snapshot.moves);
        self.adopt_tasks(&snapshot.tasks, &snapshot.attention);
        self.editors.note_capabilities(&snapshot.capabilities);
        effects.extend(
            self.editors
                .adopt(snapshot.files, &self.panes, &self.workspaces),
        );
        self.writings.adopt(snapshot.writing, &self.editors);
        self.writings
            .retain_workspaces(|ws| self.workspaces.iter().any(|w| w.workspace_id == ws));
        self.trust.adopt(snapshot.trust);
        let focus = snapshot.focus;
        let keep =
            |id: &Option<String>, exists: &dyn Fn(&str) -> bool| id.clone().filter(|id| exists(id));
        let workspace_exists = |id: &str| self.workspaces.iter().any(|w| w.workspace_id == id);
        let pane_exists = |id: &str| self.panes.iter().any(|p| p.pane_id == id);
        // A window on a workspace keeps it, whatever the engine has in focus.
        if let Some(workspace_id) = neighbour {
            self.selected_workspace = Some(workspace_id);
            self.focused_pane = None;
        } else if let Some(workspace_id) = keep(&self.selected_workspace, &workspace_exists) {
            self.selected_workspace = Some(workspace_id);
            self.focused_pane = keep(&self.focused_pane, &pane_exists);
        } else {
            // The window is being placed (a first connection, or nothing it was on survives):
            // the engine's focus chooses.
            self.focused_pane = keep(
                &focus.as_ref().and_then(|f| f.pane_id.clone()),
                &pane_exists,
            );
            self.selected_workspace = self
                .focused_pane()
                .map(|pane| pane.workspace_id.clone())
                .or_else(|| {
                    keep(
                        &focus.as_ref().and_then(|f| f.workspace_id.clone()),
                        &workspace_exists,
                    )
                })
                .or_else(|| self.workspaces.first().map(|w| w.workspace_id.clone()));
        }
        self.repair_selection();
        effects
    }

    fn default_focus(&self, workspace_id: &str) -> Option<String> {
        self.panes_of(workspace_id)
            .find(|pane| is_terminal(pane))
            // An editor tab behind the one shown stays there.
            .or_else(|| {
                self.panes_of(workspace_id)
                    .find(|pane| self.editors.shows(pane, None, &self.panes))
            })
            .map(|pane| pane.pane_id.clone())
    }

    /// Keeps the focus inside the workspace on screen, after something the engine did: it never
    /// moves the window. A pane that is gone, or was moved away, gives way to the one to return
    /// to there.
    fn repair_selection(&mut self) {
        let shown = self.selected_workspace.clone();
        let in_view = self
            .focused_pane()
            .is_some_and(|pane| Some(&pane.workspace_id) == shown.as_ref());
        if !in_view {
            self.focused_pane = shown.and_then(|id| self.pane_to_return_to(&id));
        }
        self.remember_focus();
        self.settle_agent_windows();
    }

    /// An event the client cannot read has already moved the event cursor, so ignoring it
    /// would leave the replica wrong for good. Say so and ask for a fresh snapshot, as the
    /// Swift client does by dropping the connection.
    fn notify(&mut self, name: EventName, params: Value) -> Vec<Effect> {
        match self.apply_notification(name, params) {
            Ok(effects) => effects,
            Err(error) => {
                self.report(
                    problem::kind::EVENT_UNREADABLE,
                    format!(
                        "The engine sent an unreadable {} event ({error}). Reloading its state.",
                        name.as_str()
                    ),
                );
                vec![Effect::Resync]
            }
        }
    }

    fn apply_notification(
        &mut self,
        name: EventName,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        Ok(match name {
            EventName::WorkspaceCreated => self.upsert_workspace(
                serde_json::from_value::<WorkspaceCreatedEvent>(params)?.workspace,
            ),
            EventName::WorkspaceRenamed => self.upsert_workspace(
                serde_json::from_value::<WorkspaceRenamedEvent>(params)?.workspace,
            ),
            EventName::WorkspaceLayoutUpdated => self.upsert_workspace(
                serde_json::from_value::<WorkspaceLayoutUpdatedEvent>(params)?.workspace,
            ),
            EventName::WorkspaceClosed => {
                self.close_workspace(
                    &serde_json::from_value::<WorkspaceClosedEvent>(params)?.workspace_id,
                );
                Vec::new()
            }
            EventName::PaneCreated => {
                let created = serde_json::from_value::<PaneCreatedEvent>(params)?;
                let mut effects = self.upsert_pane(created.pane);
                effects.extend(self.document_created(created.file, created.writing_document));
                effects
            }
            EventName::WritingChanged => self.writing_changed(params)?,
            EventName::DevicePairRequested
            | EventName::DevicePaired
            | EventName::DeviceRevoked
            | EventName::DevicePairTailnetChanged
            | EventName::PairResult
            | EventName::EngineReachabilityChanged => self.pairing_notification(&name, params)?,
            EventName::AvatarChanged => self.avatar_changed(params)?,
            EventName::AvatarBuildProgress => self.avatar_build_progress(params)?,
            EventName::AvatarModelsChanged => self.avatar_models_changed(params)?,
            EventName::AvatarModelsProgress => self.avatar_models_progress(params)?,
            EventName::ProjectTrustChanged => {
                let changed = serde_json::from_value::<ProjectTrustChangedEvent>(params)?;
                self.trust.changed(changed.workspace_ids, changed.trust);
                Vec::new()
            }
            EventName::PaneRenamed | EventName::PaneUpdated => {
                self.upsert_pane(serde_json::from_value::<PaneUpdatedEvent>(params)?.pane)
            }
            EventName::PaneClosed => {
                self.remove_pane(&serde_json::from_value::<PaneClosedEvent>(params)?.pane_id)
            }
            EventName::PaneStateChanged => {
                self.change_pane_state(serde_json::from_value(params)?);
                Vec::new()
            }
            EventName::PaneMessage => {
                self.terminal_message(serde_json::from_value(params)?);
                Vec::new()
            }
            EventName::MoveUpdated => {
                self.move_updated(params)?;
                Vec::new()
            }
            EventName::MoveProgress => {
                self.move_progress(params)?;
                Vec::new()
            }
            EventName::WebNavigated => {
                self.web_navigated(serde_json::from_value::<WebNavigatedEvent>(params)?);
                Vec::new()
            }
            EventName::WebAgentDriving => {
                self.web_driving(serde_json::from_value::<WebAgentDrivingEvent>(params)?);
                Vec::new()
            }
            // The engine lost the supervisor that holds the terminals and is getting it back
            // (ADR 0108): the terminals look alive and take no input until it does.
            EventName::PtydLost => self.supervisor_link(false),
            EventName::PtydReconnected => self.supervisor_link(true),
            _ if Self::handles_editor_event(&name) => self.editor_notification(&name, params)?,
            _ => self.agent_notification(name, params)?,
        })
    }

    /// Says the engine has lost its supervisor, or takes that back once it has it again: only
    /// the line it set itself, never one about something else. The words are the engine's own.
    fn supervisor_link(&mut self, connected: bool) -> Vec<Effect> {
        if !connected {
            self.report(
                problem::kind::SUPERVISOR_LOST,
                soyeht_protocol::SUPERVISOR_DISCONNECTED,
            );
        } else if self.problem.as_deref() == Some(soyeht_protocol::SUPERVISOR_DISCONNECTED) {
            self.problem = None;
        }
        Vec::new()
    }
}

mod avatar_face;
mod avatar_settings;
mod avatars;
mod editor;
mod effect;
mod pairing;
mod panes;
pub use effect::Effect;
use panes::{is_terminal, screen_for};
mod layout_draft;
mod moves;
mod new_terminal;
pub use moves::{Arrival as MoveArrival, Record as MoveRecord, Unfinished};
pub mod problem;
mod returns;
mod trust;
mod unseen;
pub use unseen::InView;
mod writing;
pub(crate) use layout_draft::same_panes;
pub use writing::Companion;
mod workspaces;
pub use workspaces::{
    FolderOpening, FolderPathProblem, RecentFolder, RenameTarget, Started, name_of, submission,
};
#[cfg(test)]
mod avatar_tests;
#[cfg(test)]
mod tests;
