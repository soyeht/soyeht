//! How the replica takes the workspaces and panes the engine reports: one that arrived or changed, one
//! that closed (and everything kept for it), a web pane that navigated, a pane whose agent state
//! moved, and what a terminal pane's stream says.

use super::{Effect, State, workspaces};
use crate::{agent::AgentView, screen::TerminalScreen, streams::StreamOutput, web_host::Badge};
use soyeht_protocol::{
    Pane, PaneMode, PaneStateChangedEvent, WebAgentDrivingEvent, WebNavigatedEvent, Workspace,
};

impl State {
    pub(super) fn close_workspace(&mut self, workspace_id: &str) {
        let order: Vec<String> = self
            .workspaces
            .iter()
            .map(|w| w.workspace_id.clone())
            .collect();
        self.workspaces.retain(|w| w.workspace_id != workspace_id);
        self.confirmed_layouts.remove(workspace_id);
        self.skills.remove(workspace_id);
        self.trust.forget(workspace_id);
        self.avatars.forget(workspace_id);
        self.editors.workspace_closed(workspace_id);
        self.left_panes.remove(workspace_id);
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

    pub(super) fn upsert_workspace(&mut self, workspace: Workspace) -> Vec<Effect> {
        self.check_layout(&workspace);
        self.confirm_layout(&workspace);
        match self
            .workspaces
            .iter_mut()
            .find(|known| known.workspace_id == workspace.workspace_id)
        {
            Some(known) => *known = workspace,
            None => self.workspaces.push(workspace),
        }
        if self.selected_workspace.is_none() {
            self.selected_workspace = self.workspaces.first().map(|w| w.workspace_id.clone());
            self.repair_selection();
        }
        Vec::new()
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
                let before = std::mem::replace(known, pane).state;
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
        self.panes.retain(|pane| pane.pane_id != pane_id);
        self.forget_left_pane(pane_id);
        self.screens.remove(pane_id);
        self.agents.remove(pane_id);
        self.unseen.remove(pane_id);
        self.message_flows.forget(pane_id);
        self.web_permissions.remove(pane_id);
        self.agent_driven.remove(pane_id);
        self.agent_driving.remove(pane_id);
        self.commands.remove(pane_id);
        let lost = self.editors.pane_closed(pane_id);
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
        lost.into_iter()
            .chain(next.map(Effect::FocusPane))
            .collect()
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

pub(super) fn screen_for(pane: &Pane) -> TerminalScreen {
    let rows = u16::try_from(pane.rows).unwrap_or(24);
    let cols = u16::try_from(pane.cols).unwrap_or(80);
    TerminalScreen::new(rows, cols)
}
