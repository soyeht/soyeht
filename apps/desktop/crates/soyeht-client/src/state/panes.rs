//! How the replica takes the workspaces and panes the engine reports: one that arrived or changed, one
//! that closed (and everything kept for it), a web pane that navigated, a pane whose agent state
//! moved, and what a terminal pane's stream says.

use super::{Connection, Effect, State, workspaces};
use crate::{
    agent::AgentView, event::Event, screen::TerminalScreen, streams::StreamOutput, web_host::Badge,
};
use soyeht_protocol::{
    Pane, PaneCreatedEvent, PaneMessageEvent, PaneMode, PaneStateChangedEvent,
    WebAgentDrivingEvent, WebNavigatedEvent, Workspace,
};

impl State {
    pub(super) fn close_workspace(&mut self, workspace_id: &str) {
        let order: Vec<String> = self
            .workspaces
            .iter()
            .map(|w| w.workspace_id.clone())
            .collect();
        self.workspaces.retain(|w| w.workspace_id != workspace_id);
        self.pending.closing.remove(workspace_id);
        self.pending.layouts.remove(workspace_id);
        self.confirmed_layouts.remove(workspace_id);
        self.layout_draft
            .take_if(|d| d.workspace_id == workspace_id);
        self.skills.remove(workspace_id);
        self.trust.forget(workspace_id);
        self.avatars.forget(workspace_id);
        self.close_avatar_settings_if_missing();
        self.editors.workspace_closed(workspace_id);
        self.writings.forget_workspace(workspace_id);
        self.left_panes.remove(workspace_id);
        self.tasks.retain(|task| task.workspace_id != workspace_id);
        self.task_details.retain(|(ws, _), _| ws != workspace_id);
        self.race_closing.retain(|(ws, _), _| ws != workspace_id);
        self.attention.remove(workspace_id);
        if self.selected_workspace.as_deref() == Some(workspace_id) {
            self.selected_workspace = workspaces::selection_after_closing(&order, workspace_id);
            self.focused_pane = None;
            self.repair_selection();
        }
    }

    /// A web pane's page is somewhere else: its address and title, and how many navigations it
    /// has begun, are the pane's own record.
    pub(super) fn web_navigated(&mut self, event: WebNavigatedEvent) {
        if let Some(pane) = self
            .panes
            .iter_mut()
            .find(|pane| pane.pane_id == event.pane_id && pane.mode == PaneMode::Web)
        {
            pane.url = Some(event.url);
            pane.title = Some(event.title);
            if let Ok(generation) = event.navigation_generation.parse() {
                pane.generation = generation;
            }
        }
    }

    /// An agent started or stopped driving a web pane.
    pub(super) fn web_driving(&mut self, event: WebAgentDrivingEvent) {
        if event.on {
            self.agent_driven.insert(event.pane_id.clone());
            self.agent_driving.insert(event.pane_id, event.domain);
        } else {
            self.agent_driving.remove(&event.pane_id);
        }
    }

    /// What a web pane says of who drives it, given whether its page is the person's and where
    /// the page is.
    pub fn web_badge(&self, pane_id: &str, person_has_control: bool, address: &str) -> Badge {
        let driving = self.agent_driving.get(pane_id);
        let domain = driving.and_then(Option::as_deref);
        Badge::of(person_has_control, driving.is_some(), domain, address)
    }

    /// Whether the engine has said an agent drove this web pane: its page learns it from here,
    /// however young it is (`web_host::Handoff`).
    pub fn agent_has_driven(&self, pane_id: &str) -> bool {
        self.agent_driven.contains(pane_id)
    }

    pub(super) fn change_pane_state(&mut self, event: PaneStateChangedEvent) {
        if let Some(pane) = self.panes.iter_mut().find(|p| p.pane_id == event.pane_id) {
            let before = std::mem::replace(&mut pane.state, event.state);
            pane.source = event.source;
            pane.confidence = event.confidence;
            pane.phrase = event.phrase;
            self.note_state_change(&event.pane_id, Some(&before));
        }
    }

    pub(super) fn terminal_message(&mut self, event: PaneMessageEvent) {
        if let Some(pane) = self.panes.iter_mut().find(|p| p.pane_id == event.pane_id) {
            crate::terminal_messages::apply_event(pane, event.message);
            if pane.terminal_messages.as_ref().is_none_or(Vec::is_empty) {
                self.terminal_messages.clear_failure(&event.pane_id);
            }
        }
    }

    /// The Paste or Dismiss of a terminal message ended.
    pub(super) fn terminal_message_call(&mut self, event: Event) -> Vec<Effect> {
        if let Event::TerminalMessageCall {
            pane_id,
            ticket,
            failure,
        } = event
        {
            self.terminal_messages.settle(&pane_id, ticket, failure);
        }
        Vec::new()
    }

    /// What the terminal-messages strip shows for `pane_id`, or `None` when unsupported or empty.
    pub fn terminal_message_strip(&self, pane_id: &str) -> Option<crate::terminal_messages::Strip> {
        if !self.terminal_messages.offered {
            return None;
        }
        let pane = self.pane(pane_id).filter(|pane| is_terminal(pane))?;
        let messages = pane.terminal_messages.as_deref()?;
        let shown = crate::terminal_messages::select(messages)?;
        crate::terminal_messages::strip(
            messages,
            self.connection != Connection::Connected || self.terminal_messages.is_busy(pane_id),
            self.terminal_messages.failure(pane_id, &shown.message_id),
        )
    }

    /// Marks a Paste or Dismiss call as running for `pane_id` and clears any previous failure.
    pub fn begin_terminal_message_call(&mut self, pane_id: &str, ticket: u64) {
        let shown = self
            .pane(pane_id)
            .and_then(|pane| crate::terminal_messages::select(pane.terminal_messages.as_deref()?));
        if let Some(message_id) = shown.map(|item| item.message_id.clone()) {
            self.terminal_messages
                .begin_call(pane_id, message_id, ticket);
        }
    }

    pub(super) fn upsert_workspace(&mut self, mut workspace: Workspace) -> Vec<Effect> {
        self.check_layout(&workspace);
        self.confirm_layout(&workspace);
        match self
            .workspaces
            .iter_mut()
            .find(|known| known.workspace_id == workspace.workspace_id)
        {
            Some(known) => {
                // An arrangement sent after this one is on screen, and its answer comes.
                if self.pending.layouts.contains_key(&workspace.workspace_id) {
                    workspace.layout = known.layout.clone();
                }
                *known = workspace;
            }
            None => self.workspaces.push(workspace),
        }
        if self.selected_workspace.is_none() {
            self.selected_workspace = self.workspaces.first().map(|w| w.workspace_id.clone());
            self.repair_selection();
        }
        Vec::new()
    }

    pub(super) fn pane_created(&mut self, created: PaneCreatedEvent) -> Vec<Effect> {
        if self.closed.contains(&created.pane.pane_id) {
            return Vec::new();
        }
        let mut effects = self.upsert_pane(created.pane);
        effects.extend(self.document_created(created.file, created.writing_document));
        effects
    }

    pub(super) fn upsert_pane(&mut self, pane: Pane) -> Vec<Effect> {
        if self.closed.contains(&pane.pane_id) {
            return Vec::new();
        }
        let mut effects = Vec::new();
        let pane_id = pane.pane_id.clone();
        let arrived = !self.panes.iter().any(|known| known.pane_id == pane_id);
        if arrived {
            self.wait_for_answer(&pane);
            effects.extend(self.editors.pane_arrived(&pane));
        }
        if pane.mode == PaneMode::Agent && !self.agents.contains_key(&pane.pane_id) {
            self.agents
                .insert(pane.pane_id.clone(), AgentView::default());
            effects.push(self.load_transcript(&pane.pane_id));
            effects.extend(self.slash_sources_for(&pane));
        }
        let new_terminal = is_terminal(&pane) && !self.screens.contains_key(&pane.pane_id);
        if new_terminal {
            self.screens.insert(pane.pane_id.clone(), screen_for(&pane));
            effects.push(Effect::SubscribeTerminal(pane.pane_id.clone()));
        }
        if let Some(view) = self.agents.get_mut(&pane.pane_id) {
            crate::agents::observe_turn(view, &pane);
        }
        match self
            .panes
            .iter_mut()
            .find(|known| known.pane_id == pane.pane_id)
        {
            Some(known) => {
                let mut pane = pane;
                if pane.terminal_messages.is_none() {
                    pane.terminal_messages = known.terminal_messages.take();
                }
                let grid_changed = is_terminal(&pane) && pane_grid(&pane) != pane_grid(known);
                let held = pane.sized_by.is_some();
                let released = known.sized_by.is_some() && !held;
                let (rows, cols) = pane_grid(&pane);
                let before = std::mem::replace(known, pane).state;
                if (grid_changed || held)
                    && let Some(screen) = self.screens.get_mut(&pane_id)
                {
                    screen.resize(rows, cols);
                }
                if released {
                    self.announced_sizes.remove(&pane_id);
                }
                self.note_state_change(&pane_id, Some(&before));
            }
            None => self.panes.push(pane),
        }
        self.repair_selection();
        if arrived {
            effects.extend(self.settle(&pane_id));
        }
        effects
    }

    pub(super) fn remove_pane(&mut self, pane_id: &str) -> Vec<Effect> {
        self.closed.insert(pane_id.to_owned());
        let closing = self
            .panes
            .iter()
            .find(|pane| pane.pane_id == pane_id)
            .filter(|pane| pane.mode == PaneMode::Editor)
            .map(|pane| pane.workspace_id.clone());
        // The tab that was on screen hands over to the one the person was on before it.
        let next = self
            .pane(pane_id)
            .filter(|pane| pane.mode == PaneMode::Editor)
            .filter(|_| self.focused_pane.as_deref() == Some(pane_id))
            .and_then(|pane| self.editors.successor_of(pane, &self.panes));
        if let Some(pane) = self.panes.iter().find(|pane| pane.pane_id == pane_id) {
            self.layout_draft
                .take_if(|d| d.workspace_id == pane.workspace_id);
        }
        self.panes.retain(|pane| pane.pane_id != pane_id);
        self.pending.closing.remove(pane_id);
        self.forget_left_pane(pane_id);
        self.screens.remove(pane_id);
        self.announced_sizes.remove(pane_id);
        self.agents.remove(pane_id);
        self.unseen.remove(pane_id);
        self.message_flows.forget(pane_id);
        self.web_permissions.remove(pane_id);
        self.agent_driven.remove(pane_id);
        self.agent_driving.remove(pane_id);
        self.commands.remove(pane_id);
        self.loops.remove(pane_id);
        self.terminal_messages.forget_pane(pane_id);
        let mut effects = self.editors.pane_closed(pane_id);
        self.writings.forget_pane(pane_id);
        // The last tab closing leaves the empty editor place, which has no file to explain.
        if let Some(workspace_id) = closing.filter(|workspace_id| {
            !self
                .panes
                .iter()
                .any(|pane| pane.mode == PaneMode::Editor && pane.workspace_id == *workspace_id)
        }) {
            self.editors.clear_refusal(&workspace_id);
        }
        self.gaps.remove(pane_id);
        if self.focused_pane.as_deref() == Some(pane_id) {
            self.focused_pane = None;
            self.repair_selection();
        }
        effects.extend(next.map(Effect::FocusPane));
        effects
    }

    /// The natural `(rows, cols)` this window last settled for `pane_id` on this connection.
    pub fn announced_size(&self, pane_id: &str) -> Option<(u16, u16)> {
        self.announced_sizes.get(pane_id).copied()
    }

    /// Fits a terminal's screen to the room its view has, following contract 28 §6. Returns the
    /// size to tell the engine when a resize should be sent.
    pub fn fit_terminal(&mut self, pane_id: &str, rows: u16, cols: u16) -> Option<(u16, u16)> {
        if rows == 0 || cols == 0 || !self.screens.contains_key(pane_id) {
            return None;
        }
        let wanted = TerminalScreen::fitted(rows, cols);
        if self.announced_sizes.get(pane_id) == Some(&wanted) {
            return None;
        }
        self.announced_sizes.insert(pane_id.to_owned(), wanted);
        let pane = self.pane(pane_id);
        if let Some(sized) = pane.and_then(|pane| pane.sized_by.as_ref()) {
            let return_to = TerminalScreen::fitted(
                u16::try_from(sized.rows).unwrap_or(24),
                u16::try_from(sized.cols).unwrap_or(80),
            );
            return (return_to != wanted).then_some(wanted);
        }
        let pane_size = pane.map(pane_grid);
        let screen = self.screens.get_mut(pane_id)?;
        if screen.size() == wanted && pane_size == Some(wanted) {
            return None;
        }
        screen.resize(wanted.0, wanted.1);
        Some(wanted)
    }

    pub(super) fn terminal_output(&mut self, output: StreamOutput) {
        match output {
            StreamOutput::Reset { pane_id } => {
                self.gaps.remove(&pane_id);
                if let Some(screen) = self.screens.get_mut(&pane_id) {
                    screen.reset();
                }
            }
            StreamOutput::Bytes { pane_id, bytes } => {
                if let Some(screen) = self.screens.get_mut(&pane_id) {
                    screen.feed(&bytes);
                }
            }
            StreamOutput::Gap { pane_id } => {
                self.gaps.insert(pane_id);
            }
            StreamOutput::WrittenAt { pane_id, size } => {
                if let Some(screen) = self.screens.get_mut(&pane_id) {
                    screen.written_at(size);
                }
            }
            StreamOutput::Resized { pane_id, size } => {
                if let Some(screen) = self.screens.get_mut(&pane_id) {
                    screen.resized_to(size);
                }
            }
        }
    }
}

pub(super) fn is_terminal(pane: &Pane) -> bool {
    pane.mode == PaneMode::Terminal
}

pub(super) fn pane_grid(pane: &Pane) -> (u16, u16) {
    let rows = u16::try_from(pane.rows).unwrap_or(24);
    let cols = u16::try_from(pane.cols).unwrap_or(80);
    TerminalScreen::fitted(rows, cols)
}

pub(super) fn screen_for(pane: &Pane) -> TerminalScreen {
    let (rows, cols) = pane_grid(pane);
    TerminalScreen::new(rows, cols)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event,
        snapshot::Snapshot,
        testing::{connected, event, pane, pane_json, rows, workspace},
    };
    use serde_json::json;
    use soyeht_protocol::EventName;

    fn updated_pane(rows: u32, cols: u32, sized_by: Option<(u32, u32)>) -> Event {
        let mut p = pane_json("t1", "w", "terminal");
        p["rows"] = json!(rows);
        p["cols"] = json!(cols);
        if let Some((r, c)) = sized_by {
            p["sizedBy"] = json!({
                "deviceId": "phone-1",
                "name": "iPhone",
                "since": "now",
                "rows": r,
                "cols": c,
            });
        }
        event(
            EventName::PaneUpdated,
            json!({"eventId": "1", "at": "now", "pane": p}),
        )
    }

    #[test]
    fn sized_by_keeps_pane_grid_sends_natural_once_and_restores_on_release() {
        let mut state = connected(&[("t1", "terminal")]);
        assert_eq!(state.fit_terminal("t1", 24, 80), None);
        assert_eq!(state.fit_terminal("t1", 0, 80), None);
        assert_eq!(state.fit_terminal("t1", 24, 0), None);
        state.apply(updated_pane(30, 40, Some((24, 80))));
        assert_eq!(state.screen("t1").unwrap().size(), (30, 40));
        // Layout changes while held: sends natural size once, leaves screen at holder's grid.
        assert_eq!(state.fit_terminal("t1", 28, 90), Some((28, 90)));
        assert_eq!(state.fit_terminal("t1", 28, 90), None);
        assert_eq!(state.screen("t1").unwrap().size(), (30, 40));
        // Release restores the pane's grid by itself.
        state.apply(updated_pane(28, 90, None));
        assert_eq!(state.screen("t1").unwrap().size(), (28, 90));
        assert_eq!(state.fit_terminal("t1", 28, 90), None);
    }

    #[test]
    fn remote_resize_updates_live_screen_without_loop_and_reconnect_restores_window_size() {
        let mut state = connected(&[("t1", "terminal")]);
        assert_eq!(state.fit_terminal("t1", 24, 80), None);
        state.apply(updated_pane(10, 30, None));
        assert_eq!(state.screen("t1").unwrap().size(), (10, 30));
        state.apply(Event::Terminal(StreamOutput::Bytes {
            pane_id: "t1".into(),
            bytes: b"1234567890123456789012345\r\n".to_vec(),
        }));
        assert_eq!(rows(state.screen("t1").unwrap())[0].len(), 25);
        // Same window layout does not bounce a resize back to the other client.
        assert_eq!(state.fit_terminal("t1", 24, 80), None);
        // Reconnect with a different remote size sends this window's size again.
        let mut remote = pane("t1", "w", "terminal");
        (remote.rows, remote.cols) = (40, 120);
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w")],
            panes: vec![remote],
            ..Snapshot::default()
        }));
        assert_eq!(state.screen("t1").unwrap().size(), (40, 120));
        assert_eq!(state.fit_terminal("t1", 24, 80), Some((24, 80)));
        assert_eq!(state.screen("t1").unwrap().size(), (24, 80));
    }

    #[test]
    fn closing_a_workspace_drops_its_tasks_details_and_attention() {
        let task = |ws: &str| {
            json!({"workspaceId": ws, "taskId": "WS-1", "title": "t", "description": "d",
                "mustNotChange": "m", "state": "todo", "priority": "medium", "dependencies": [],
                "currentAttempt": 0, "prContract": false, "createdAt": "now", "createdBy": "you",
                "version": 1, "phrase": ""})
        };
        let mut state = State::default();
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w"), workspace("v")],
            panes: vec![pane("a", "w", "agent"), pane("b", "v", "agent")],
            tasks: vec![task("w"), task("v")],
            attention: vec![
                json!({"attentionId": "x1", "paneId": "a", "message": "m", "createdAt": "now"}),
                json!({"attentionId": "x2", "paneId": "b", "message": "m", "createdAt": "now"}),
            ],
            ..Snapshot::default()
        }));
        for ws in ["w", "v"] {
            let detail = json!({"task": task(ws), "subitems": [], "comments": [],
                "attempts": [], "history": []});
            state.apply(Event::Task(crate::tasks::TaskUpdate::Detail(Box::new(
                serde_json::from_value(detail).unwrap(),
            ))));
        }
        state.apply(event(
            EventName::WorkspaceClosed,
            json!({"eventId": "1", "at": "now", "workspaceId": "w"}),
        ));
        assert!(state.tasks_in("w").next().is_none() && state.task_detail("w", "WS-1").is_none());
        assert!(state.attention_in("w").is_empty() && state.attention_in("v").len() == 1);
        assert!(state.task("v", "WS-1").is_some() && state.task_detail("v", "WS-1").is_some());
    }

    #[test]
    fn removing_pane_forgets_loop_and_losing_workspace_forgets_race_and_writing_sections() {
        let mut state = connected(&[("a", "agent")]);
        let loop_cfg: soyeht_protocol::LoopConfig = serde_json::from_value(json!({
            "prompt": "go", "interval": 60, "maxRounds": 3,
            "stopWhen": "round_limit", "enabled": true
        }))
        .unwrap();
        state.apply(Event::LoopSet {
            pane_id: "a".into(),
            config: loop_cfg,
            ticket: 1,
        });
        let section = soyeht_protocol::WritingSection::Texts;
        let dropped = |s: &State, ws: &str| {
            s.race_closing.is_empty() && s.writings.section(ws, &section).is_none()
        };
        state
            .race_closing
            .insert(("w".into(), "T-1".into()), Some("a".into()));
        state.writing_list("w", &section, false);
        state.apply(event(
            EventName::PaneClosed,
            json!({"eventId": "1", "at": "now", "paneId": "a", "workspaceId": "w"}),
        ));
        assert!(!state.loops.contains_key("a"));

        state.apply(event(
            EventName::WorkspaceClosed,
            json!({"eventId": "2", "at": "now", "workspaceId": "w"}),
        ));
        assert!(dropped(&state, "w"));

        state
            .race_closing
            .insert(("v".into(), "T-2".into()), Some("b".into()));
        state.writing_list("v", &section, false);
        state.apply(Event::Connected(Snapshot::default()));
        assert!(dropped(&state, "v"));
    }

    #[test]
    fn adopt_prunes_the_layouts_and_editor_maps_of_a_closed_workspace() {
        use crate::editor::{EditorEvent, Failure, refusal::Refusal};
        use soyeht_protocol::{EditorTabsListResult, FileDocument};

        let doc = |file: &str, pane_id: &str, ws: &str| -> FileDocument {
            serde_json::from_value(json!({
                "fileId": file, "paneId": pane_id, "workspaceId": ws,
                "path": format!("src/{file}.rs"), "language": "rust", "revision": "1",
                "diskRevision": "1", "lineCount": 1, "byteCount": "1", "dirty": false,
                "conflicted": false, "watching": true
            }))
            .unwrap()
        };
        let tabs_event = |ws: &str, pane_id: &str, file_id: &str| {
            let tabs: EditorTabsListResult = serde_json::from_value(json!({
                "workspaceId": ws,
                "tabs": [{"paneId": pane_id, "fileId": file_id, "path": "a.rs", "preview": false}]
            }))
            .unwrap();
            Event::Editor(EditorEvent::Tabs(tabs))
        };
        let refused_event = |ws: &str| {
            Event::Editor(EditorEvent::Failed(Failure::Refused {
                workspace_id: ws.into(),
                refusal: Refusal {
                    path: "a.bin".into(),
                    text: "binary",
                },
            }))
        };
        let mut state = State::default();
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("keep"), workspace("gone")],
            panes: vec![pane("e1", "keep", "editor"), pane("e2", "gone", "editor")],
            files: vec![doc("f1", "e1", "keep"), doc("f2", "e2", "gone")],
            ..Snapshot::default()
        }));
        for (ws, pane_id, file_id) in [("keep", "e1", "f1"), ("gone", "e2", "f2")] {
            state.apply(tabs_event(ws, pane_id, file_id));
            state.focus_pane(pane_id);
            state.apply(refused_event(ws));
        }
        assert_eq!(
            state.editors.has_workspace_state("keep"),
            (true, true, true)
        );
        assert_eq!(
            state.editors.has_workspace_state("gone"),
            (true, true, true)
        );

        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("keep")],
            panes: vec![pane("e1", "keep", "editor")],
            files: vec![doc("f1", "e1", "keep")],
            ..Snapshot::default()
        }));
        assert!(state.confirmed_layouts.contains_key("keep"));
        assert!(!state.confirmed_layouts.contains_key("gone"));
        assert_eq!(
            state.editors.has_workspace_state("keep"),
            (true, true, true)
        );
        assert_eq!(
            state.editors.has_workspace_state("gone"),
            (false, false, false)
        );
    }

    /// The answer to request `ticket`, then the pane it opened.
    fn opened(state: &mut State, ticket: u64, pane_id: &str, workspace_id: &str) -> Vec<Effect> {
        let pane = pane_json(pane_id, workspace_id, "terminal");
        let created = json!({"eventId": pane_id, "at": "now", "pane": pane});
        let mut effects = state.apply(Event::Opened {
            ticket,
            pane_id: pane_id.into(),
        });
        effects.extend(state.apply(event(EventName::PaneCreated, created)));
        effects
    }

    #[test]
    fn late_pane_and_workspace_opens_keep_focus_when_the_person_moved() {
        let mut state = connected(&[("t1", "terminal"), ("t2", "terminal")]);
        state.expect_open(1, "w");
        state.focus_pane("t2");
        let effects = opened(&mut state, 1, "t3", "w");
        assert!(!effects.contains(&Effect::FocusPane("t3".into())));
        assert_eq!(state.focused_pane().unwrap().pane_id, "t2");
        assert_eq!(state.pane_to_return_to("w").as_deref(), Some("t3"));

        // Staying put focuses the new pane.
        state.expect_open(2, "w");
        let effects = opened(&mut state, 2, "t4", "w");
        assert!(effects.contains(&Effect::FocusPane("t4".into())));

        // Switching workspace before `WorkspaceOpened` leaves selection and first pane alone.
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w1"), workspace("w2")],
            panes: vec![pane("p1", "w1", "terminal"), pane("p2", "w2", "terminal")],
            ..Snapshot::default()
        }));
        state.expect_workspace(3);
        state.select_workspace("w2");
        let effects = state.apply(Event::WorkspaceOpened {
            ticket: 3,
            workspace: workspace("w3"),
        });
        assert!(!effects.is_empty());
        assert_eq!(state.selected_workspace_id().as_deref(), Some("w2"));
        assert!(state.workspace("w3").is_some());
        let effects = opened(&mut state, 3, "p3", "w3");
        assert!(!effects.contains(&Effect::FocusPane("p3".into())));
        assert_eq!(state.selected_workspace_id().as_deref(), Some("w2"));
        assert_eq!(state.pane_to_return_to("w3").as_deref(), Some("p3"));

        // A pane closed by the engine while an open is on its way still lets the late pane focus.
        let mut state = connected(&[("t1", "terminal"), ("t2", "terminal")]);
        state.expect_open(4, "w");
        let closed = json!({"eventId": "4", "at": "now", "paneId": "t1", "workspaceId": "w"});
        state.apply(event(EventName::PaneClosed, closed));
        assert_eq!(state.focused_pane().unwrap().pane_id, "t2");
        let effects = opened(&mut state, 4, "t5", "w");
        assert!(effects.contains(&Effect::FocusPane("t5".into())));
    }

    #[test]
    fn duplicate_close_is_blocked_while_in_flight_and_freed_on_failure_or_disconnect() {
        let mut state = connected(&[("t1", "terminal")]);
        let failed = || Event::Problem {
            cause: "internal".into(),
            message: "failed".into(),
        };
        assert!(!state.close_pane_effects("t1").is_empty());
        assert!(state.is_closing("t1"));
        assert!(state.close_pane_effects("t1").is_empty());
        state.apply(failed());
        assert!(!state.is_closing("t1"));
        assert!(!state.close_pane_effects("t1").is_empty());
        state.apply(Event::Disconnected("lost".into()));
        assert!(!state.is_closing("t1"));

        assert!(!state.close_workspace_effects("w", &[]).is_empty());
        assert!(state.is_closing("w"));
        assert!(state.close_workspace_effects("w", &[]).is_empty());
        state.apply(failed());
        assert!(!state.is_closing("w"));
    }

    #[test]
    fn layout_draft_clears_on_disconnect_adopt_workspace_close_and_pane_close() {
        let snap = || Snapshot {
            workspaces: vec![workspace("w"), workspace("v")],
            panes: vec![
                pane("a", "w", "terminal"),
                pane("b", "w", "terminal"),
                pane("c", "v", "terminal"),
            ],
            ..Snapshot::default()
        };
        let mut state = State::default();
        state.apply(Event::Connected(snap()));
        let tree = state.layout("w", |_| true).unwrap();

        state.draft_layout("w", tree.clone());
        state.apply(Event::Disconnected("lost".into()));
        assert!(state.layout_draft.is_none());

        state.draft_layout("w", tree.clone());
        state.apply(Event::Connected(snap()));
        assert!(state.layout_draft.is_none());

        state.draft_layout("w", tree.clone());
        state.apply(event(
            EventName::PaneClosed,
            json!({"eventId": "1", "at": "now", "paneId": "c", "workspaceId": "v"}),
        ));
        assert!(state.layout_draft.is_some());
        state.apply(event(
            EventName::PaneClosed,
            json!({"eventId": "2", "at": "now", "paneId": "a", "workspaceId": "w"}),
        ));
        assert!(state.layout_draft.is_none());

        state.draft_layout("w", tree);
        state.apply(event(
            EventName::WorkspaceClosed,
            json!({"eventId": "3", "at": "now", "workspaceId": "v"}),
        ));
        assert!(state.layout_draft.is_some());
        state.apply(event(
            EventName::WorkspaceClosed,
            json!({"eventId": "4", "at": "now", "workspaceId": "w"}),
        ));
        assert!(state.layout_draft.is_none());
    }
}
