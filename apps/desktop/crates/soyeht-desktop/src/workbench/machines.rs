//! The machines of the window (contract 22, ADR 0178): the engine of this computer and one handle
//! for each saved machine. The window shows one machine at a time and keeps the others where they
//! were: every id the window keeps (a selected pane, a draft, a scroll position, an open question)
//! belongs to the machine it came from, so when the machine in view changes, everything keyed by
//! such an id changes with it, as one piece, and a request is sent on the connection of the
//! machine in view and on no other.

use super::Workbench;
use crate::{
    destination::Destination,
    pairing_ui::PairingUi,
    pane_ui::{PaneUis, ProjectPanels},
    rename::Rename,
    stage::Stage,
    start_flow::StartUi,
    switch_flow::SwitchDraft,
    tasks_ui::TasksUi,
    views::Replies,
    writing_ui::Places,
};
use gpui::{Context, Task};
use soyeht_client::{
    Command, Effect, Engine, Error, Event, State,
    attention::Cursor,
    machines::{Clock, MachineId, Presence, Set, Target},
};
use std::{
    collections::{HashMap, HashSet},
    time::SystemTime,
};

/// What a machine that is not in view keeps of the window: its replica, and each part of the
/// window that holds one of its ids. [`Parked::exchange`] puts it in place of the machine in view.
pub(crate) struct Parked {
    state: State,
    panes: PaneUis,
    tasks_ui: TasksUi,
    markdown: Replies,
    start: Option<StartUi>,
    stage: Stage,
    panels: ProjectPanels,
    places: Places,
    destination: Destination,
    closing_workspace: Option<String>,
    rename: Option<Rename>,
    switch: Option<SwitchDraft>,
    web_shown: HashSet<String>,
    focus_request: Option<String>,
    trust_sheet_holds_keys: bool,
    pairing_ui: PairingUi,
    seen: Cursor,
}

impl Parked {
    /// A machine nothing has been shown of yet.
    fn new() -> Self {
        Self {
            state: State::default().with_sizing(crate::views::sizing),
            panes: PaneUis::default(),
            tasks_ui: TasksUi::default(),
            markdown: Replies::default(),
            start: None,
            stage: Stage::new(),
            panels: ProjectPanels::default(),
            places: Places::default(),
            destination: Destination::default(),
            closing_workspace: None,
            rename: None,
            switch: None,
            web_shown: HashSet::new(),
            focus_request: None,
            trust_sheet_holds_keys: false,
            pairing_ui: PairingUi::default(),
            seen: Cursor::default(),
        }
    }

    /// Swaps what this holds with what the window holds for the machine in view.
    fn exchange(&mut self, window: &mut Workbench) {
        use std::mem::swap;
        swap(&mut self.state, &mut window.state);
        swap(&mut self.panes, &mut window.panes);
        swap(&mut self.tasks_ui, &mut window.tasks_ui);
        swap(&mut self.markdown, &mut window.markdown);
        swap(&mut self.start, &mut window.start);
        swap(&mut self.stage, &mut window.stage);
        swap(&mut self.panels, &mut window.panels);
        swap(&mut self.places, &mut window.places);
        swap(&mut self.destination, &mut window.destination);
        swap(&mut self.closing_workspace, &mut window.closing_workspace);
        swap(&mut self.rename, &mut window.rename);
        swap(&mut self.switch, &mut window.switch);
        swap(&mut self.web_shown, &mut window.web_shown);
        swap(&mut self.focus_request, &mut window.focus_request);
        swap(
            &mut self.trust_sheet_holds_keys,
            &mut window.trust_sheet_holds_keys,
        );
        swap(&mut self.pairing_ui, &mut window.pairing_ui);
        window.alerts.exchange_seen(&mut self.seen);
    }
}

/// The machines of the window and which one is in view.
pub(crate) struct Roster {
    set: Set,
    current: MachineId,
    presences: HashMap<MachineId, Presence>,
    parked: HashMap<MachineId, Parked>,
    clock: Clock,
    /// What reads the events of each machine into the window.
    _listeners: HashMap<MachineId, Task<()>>,
}

/// One machine as the list of machines shows it.
pub(crate) struct Row<'a> {
    pub id: MachineId,
    pub name: String,
    pub in_view: bool,
    pub presence: &'a Presence,
    pub target: Option<Target>,
}

impl Roster {
    pub(crate) fn new(set: Set) -> Self {
        let mut presences = HashMap::new();
        let mut parked = HashMap::new();
        for machine in set.machines() {
            presences.insert(machine.id.clone(), Presence::default());
            if machine.id != MachineId::local() {
                parked.insert(machine.id.clone(), Parked::new());
            }
        }
        Self {
            set,
            current: MachineId::local(),
            presences,
            parked,
            clock: Clock::starting(SystemTime::now()),
            _listeners: HashMap::new(),
        }
    }

    /// The engine of the machine in view.
    pub(crate) fn engine(&self) -> Option<&Engine> {
        self.set
            .machine(&self.current)
            .map(|machine| &machine.engine)
    }

    /// The engine of this computer, whichever machine is in view.
    pub(crate) fn local_engine(&self) -> Option<&Engine> {
        self.set
            .machine(&MachineId::local())
            .map(|machine| &machine.engine)
    }

    /// Whether the machine in view is the one this window runs on.
    pub(crate) fn in_view_is_local(&self) -> bool {
        self.current == MachineId::local()
    }

    /// Every machine, the local one first, as the list shows them.
    pub(crate) fn rows(&self) -> Vec<Row<'_>> {
        self.set
            .machines()
            .iter()
            .filter_map(|machine| {
                Some(Row {
                    id: machine.id.clone(),
                    name: if machine.id == MachineId::local() {
                        "This computer".to_owned()
                    } else {
                        machine.name.clone()
                    },
                    in_view: machine.id == self.current,
                    presence: self.presences.get(&machine.id)?,
                    target: self.set.target(&machine.id),
                })
            })
            .collect()
    }

    /// What the machine in view is called.
    pub(crate) fn in_view_name(&self) -> String {
        self.rows()
            .into_iter()
            .find(|row| row.in_view)
            .map(|row| row.name)
            .unwrap_or_default()
    }

    /// The presence of the machine in view.
    pub(crate) fn presence(&self) -> Option<&Presence> {
        self.presences.get(&self.current)
    }

    /// The replica of `id` when it is not the one in view.
    pub(crate) fn parked_state(&self, id: &MachineId) -> Option<&State> {
        self.parked.get(id).map(|parked| &parked.state)
    }

    /// Whether there is any machine but this computer.
    pub(crate) fn has_remote(&self) -> bool {
        self.set.machines().len() > 1
    }
}

impl Workbench {
    /// Starts reading the events of every machine of the roster into the window.
    pub(crate) fn listen_to_machines(&mut self, cx: &mut Context<Self>) {
        let machines: Vec<_> = self
            .machines
            .set
            .machines()
            .iter()
            .map(|machine| (machine.id.clone(), machine.events.clone()))
            .collect();
        for (id, inbox) in machines {
            let task = machine_task(id.clone(), inbox, cx);
            self.machines._listeners.insert(id, task);
        }
    }

    /// What the machine `id` told the window.
    pub(super) fn apply_from(
        &mut self,
        id: &MachineId,
        events: Vec<Event>,
        cx: &mut Context<Self>,
    ) {
        let Some(presence) = self.machines.presences.get_mut(id) else {
            // A machine that was removed while its events were on the way.
            return;
        };
        for event in &events {
            presence.apply(event);
        }
        if id == &self.machines.current {
            self.apply(events, cx);
            return;
        }
        let Roster { set, parked, .. } = &mut self.machines;
        if let (Some(parked), Some(machine)) = (parked.get_mut(id), set.machine(id)) {
            let shown = events
                .iter()
                .any(|event| !matches!(event, Event::Terminal(_)));
            for event in events {
                let effects = parked.state.apply(event);
                carry_out(&machine.engine, &mut parked.state, effects);
            }
            // Only the list of machines and its marks can have changed on screen.
            if shown {
                cx.notify();
            }
        }
    }

    /// Puts `id` in view: its workspaces, panes and everything the window keeps for them take the
    /// place of the machine that was.
    pub(crate) fn switch_machine(&mut self, id: &MachineId, cx: &mut Context<Self>) {
        if id == &self.machines.current {
            return;
        }
        let Some(mut incoming) = self.machines.parked.remove(id) else {
            return;
        };
        incoming.exchange(self);
        let left = std::mem::replace(&mut self.machines.current, id.clone());
        self.machines.parked.insert(left, incoming);
        self.menus.close();
        self.sync_web();
        self.forget_closed_panes();
        self.restore_returned_prompts(cx);
        self.restore_failed_start(cx);
        cx.notify();
    }

    /// Opens a workspace of a machine, which brings the machine into view.
    pub(crate) fn select_machine_workspace(
        &mut self,
        id: &MachineId,
        workspace_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.switch_machine(id, cx);
        self.select_workspace(workspace_id, cx);
    }

    /// "Try again": dials the machine now, whatever wait it is in.
    pub(crate) fn try_machine_again(&mut self, id: &MachineId, cx: &mut Context<Self>) {
        if let Some(machine) = self.machines.set.machine(id) {
            machine.engine.try_again();
        }
        if let Some(presence) = self.machines.presences.get_mut(id) {
            presence.trying_again();
        }
        cx.notify();
    }

    /// The person accepts the engine that answered in place of the one the machine had
    /// (`machineEngineChangedConfirm`): nothing kept for the old one is used, and it is dialled.
    pub(crate) fn confirm_machine(&mut self, id: &MachineId, cx: &mut Context<Self>) {
        let answered = self
            .machines
            .presences
            .get(id)
            .and_then(|presence| presence.changed_to().map(str::to_owned));
        if let Some(answered) = answered {
            self.machines.set.confirm(id, &answered);
            if let Some(presence) = self.machines.presences.get_mut(id) {
                presence.trying_again();
            }
            // What was kept for the old engine is dropped with its replica.
            if let Some(parked) = self.machines.parked.get_mut(id) {
                *parked = Parked::new();
            }
        }
        cx.notify();
    }

    /// The system woke: every route follows the rule of contract 22, section 8.
    pub(super) fn check_wake(&mut self) {
        if self.machines.clock.woke(SystemTime::now()) {
            self.machines.set.wake();
        }
    }
}

/// Reads the events of one machine into the window, in batches, as the window always has.
fn machine_task(
    id: MachineId,
    inbox: async_channel::Receiver<Event>,
    cx: &mut Context<Workbench>,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        while let Ok(first) = inbox.recv().await {
            let mut batch = vec![first];
            while batch.len() < super::EVENTS_PER_BATCH {
                match inbox.try_recv() {
                    Ok(event) => batch.push(event),
                    // ignored: nothing more is waiting, or the channel closed, which the next
                    // `recv` above reports by ending the loop.
                    Err(_) => break,
                }
            }
            if this
                .update(cx, |this, cx| this.apply_from(&id, batch, cx))
                .is_err()
            {
                break;
            }
        }
    })
}

/// Does what the replica of a machine that is not in view asks of its engine. What only the window
/// in front can do (taking the keyboard) waits until the machine is in view.
fn carry_out(engine: &Engine, state: &mut State, effects: Vec<Effect>) {
    let mut pending = effects;
    while !pending.is_empty() {
        let mut next = Vec::new();
        for effect in pending {
            let mut commands = effect.commands();
            match effect {
                Effect::Resync => engine.resync(),
                Effect::StoreLayout {
                    workspace_id,
                    layout,
                } => commands.push(Command::SetLayout {
                    workspace_id,
                    layout,
                }),
                Effect::Send(command) => commands.push(command),
                _ => {}
            }
            for command in commands {
                let failure = command.failure(&Error::Busy);
                if engine.send(command).is_err()
                    && let Some(event) = failure
                {
                    next.extend(state.apply(event));
                }
            }
        }
        pending = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_client::machines::Status;
    use std::path::PathBuf;

    fn alone() -> Roster {
        let (engine, unreached) = Engine::start(PathBuf::from("no-engine.sock"));
        // Its threads stop when nobody listens: the receiver lives as long as the test.
        std::mem::forget(unreached);
        let (_, events) = async_channel::unbounded();
        Roster::new(Set::replay(engine, events))
    }

    #[test]
    fn a_window_with_no_other_machine_has_this_computer_in_view_and_no_machine_button() {
        let roster = alone();
        assert!(!roster.has_remote());
        assert!(roster.in_view_is_local());
        assert_eq!(roster.in_view_name(), "This computer");
        let rows = roster.rows();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].in_view && rows[0].target.is_none());
        assert_eq!(rows[0].presence.status(), &Status::Connecting);
        assert!(roster.engine().is_some() && roster.local_engine().is_some());
    }
}
