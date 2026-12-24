//! The machines of the window (contract 22, ADR 0178): the engine of this computer and one handle
//! for each saved machine. The window shows one machine at a time and keeps the others where they
//! were: every id the window keeps (a selected pane, a draft, a scroll position, an open question)
//! belongs to the machine it came from, so when the machine in view changes, everything keyed by
//! such an id changes with it, as one piece, and a request is sent on the connection of the
//! machine in view and on no other.

pub(crate) mod form;
mod press;

use super::Workbench;
use crate::{
    destination::Destination,
    layout_edit::TerminalPlace,
    pairing_ui::PairingUi,
    pane_ui::{PaneUis, ProjectPanels},
    stage::Stage,
    switch_flow::SwitchDraft,
    tasks_ui::TasksUi,
    views::Replies,
    writing_ui::Places,
};
use gpui::{Context, Task};
use press::show_dialling;
use soyeht_client::{
    Command, Connection, Effect, Engine, Error, Event, InView, State,
    attention::Cursor,
    file_links::Dialect,
    machines::{
        self, Clock, EngineInView, Linger, MachineId, NotAdded, Presence, Route, Set, Target,
    },
    r#move::Held,
};
use soyeht_protocol::client_policy::{MACHINE_NOT_SAVED, MACHINE_SAME_ENGINE};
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
    start: Option<crate::start_flow::StartUi>,
    stage: Stage,
    panels: ProjectPanels,
    places: Places,
    destination: Destination,
    closing_workspace: Option<String>,
    rename: Option<crate::rename::Rename>,
    switch: Option<SwitchDraft>,
    web_shown: HashSet<String>,
    focus_request: Option<String>,
    trust_sheet_holds_keys: bool,
    pairing_ui: PairingUi,
    /// The move open on one of its panes, which goes on while another machine is in view, and
    /// what hears it.
    moving: Option<Held>,
    move_updates: Option<Task<()>>,
    seen: Cursor,
}

impl Parked {
    /// A machine nothing has been shown of yet.
    fn new() -> Self {
        Self {
            state: State::default().with_sizing(crate::views::sizing),
            stage: Stage::new(),
            start: None,
            panes: PaneUis::default(),
            markdown: Replies::default(),
            tasks_ui: TasksUi::default(),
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
            moving: None,
            move_updates: None,
            seen: Cursor::default(),
        }
    }

    /// Swaps what this holds with what the window holds for the machine in view.
    fn exchange(&mut self, window: &mut Workbench) {
        use std::mem::swap;
        swap(&mut self.state, &mut window.state);
        // Nothing of the machine that leaves is drawn; the one that arrives says so on its frame.
        self.state.show(InView::Nothing);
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
        swap(&mut self.moving, &mut window.moving);
        swap(&mut self.move_updates, &mut window.move_updates);
        window.alerts.exchange_seen(&mut self.seen);
        // The sheet of the avatar is drawn by `avatar_ui`, which is closed with it: the replica that
        // leaves the view must not keep a sheet open that nothing draws.
        self.state.close_avatar_settings();
        // What is open about a machine's ids (a harness whose status is explained, a skill being
        // made, an avatar sheet, text being composed, a field waiting for the keyboard) is of the
        // machine that was in view: it is closed, not carried over to one it does not belong to.
        let prefs = &mut window.prefs;
        prefs.status_open = None;
        prefs.mode_menu = None;
        prefs.skill_form = None;
        prefs.skill_to_delete = None;
        window.avatar_ui = None;
        window.preedit = None;
        window.field_request = None;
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
    listeners: HashMap<MachineId, Task<()>>,
    /// The sheet that adds a machine, while it is open.
    adding: Option<form::AddForm>,
}

/// One machine as the list of machines shows it.
pub(crate) struct Row<'a> {
    pub id: MachineId,
    pub name: String,
    /// This computer's own engine.
    pub local: bool,
    /// How many requests agents of this machine wait on, as its own replica counts them.
    pub waiting: usize,
    pub in_view: bool,
    pub presence: &'a Presence,
    pub target: Option<Target>,
}

impl Row<'_> {
    /// The warning that the machine's programs stop at the last logout. It is said of another
    /// machine only: the person is logged in to this one.
    pub(crate) fn linger(&self) -> Option<Linger> {
        (!self.local).then(|| self.presence.linger()).flatten()
    }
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
            listeners: HashMap::new(),
            adding: None,
        }
    }

    /// Keeps a machine the person adds by its `ssh` target, or says why it was not added. One that
    /// could not be written to the file would be gone at the next start: it is taken out again, as
    /// `Set::keep_paired` does, so that no machine is here for one session only.
    fn keep(&mut self, name: &str, target: Target) -> Result<MachineId, &'static str> {
        match self.set.add(name, Route::Ssh { target }) {
            Ok(id) => Ok(id),
            Err(NotAdded::Unsaved(id)) => {
                self.set.remove(&id);
                Err(MACHINE_NOT_SAVED)
            }
            Err(NotAdded::SameEngine(_)) => Err(MACHINE_SAME_ENGINE),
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

    /// The machine in view. Work that finishes later (a picker, files being read) says for which
    /// machine it was begun and is dropped when another is in view by then.
    pub(crate) fn in_view(&self) -> &MachineId {
        &self.current
    }

    /// Whether the machine in view is the one this window runs on.
    pub(crate) fn in_view_is_local(&self) -> bool {
        self.current == MachineId::local()
    }

    /// Whether the machine in view is reached by `ssh`. A pairing is not offered there (contract 22,
    /// section 3): its code is meant to be typed at the machine.
    pub(crate) fn in_view_by_ssh(&self) -> bool {
        self.set.target(&self.current).is_some()
    }

    /// Every machine, the local one first, as the list shows them.
    pub(crate) fn rows<'a>(&'a self, window_state: Option<&'a State>) -> Vec<Row<'a>> {
        self.set
            .machines()
            .iter()
            .filter_map(|machine| {
                let in_view = machine.id == self.current;
                let replica = if in_view {
                    window_state
                } else {
                    self.parked.get(&machine.id).map(|parked| &parked.state)
                };
                Some(Row {
                    local: machine.id == MachineId::local(),
                    waiting: replica.map_or(0, |state| state.waiting_requests(None)),
                    id: machine.id.clone(),
                    name: if machine.id == MachineId::local() {
                        machines::THIS_COMPUTER.to_owned()
                    } else {
                        machine.name.clone()
                    },
                    in_view,
                    presence: self.presences.get(&machine.id)?,
                    target: self.set.target(&machine.id),
                })
            })
            .collect()
    }

    /// What the machine in view is called.
    pub(crate) fn in_view_name(&self) -> String {
        self.rows(None)
            .into_iter()
            .find(|row| row.in_view)
            .map(|row| row.name)
            .unwrap_or_default()
    }

    /// How the paths shown by the machine in view are written; none while it has not said.
    pub(crate) fn in_view_dialect(&self) -> Option<Dialect> {
        machines::paths_dialect(&self.current, self.presence())
    }

    /// The presence of the machine in view.
    pub(crate) fn presence(&self) -> Option<&Presence> {
        self.presences.get(&self.current)
    }

    /// What a place with nothing to draw may say, `state` being the replica of the machine in view.
    pub(crate) fn engine_in_view(&self, state: &State) -> EngineInView {
        let silent = Presence::default();
        let machine = (!self.in_view_is_local()).then(|| self.presence().unwrap_or(&silent));
        EngineInView::of(
            machine,
            state.connection == Connection::Connected,
            state.readiness().complete,
        )
    }

    /// The replica of `id` when it is not the one in view.
    pub(crate) fn parked_state(&self, id: &MachineId) -> Option<&State> {
        self.parked.get(id).map(|parked| &parked.state)
    }

    /// The open moves of the machines that are not in view.
    pub(crate) fn parked_moves(&self) -> impl Iterator<Item = &Held> {
        self.parked
            .values()
            .filter_map(|parked| parked.moving.as_ref())
    }

    /// Whether there is any machine but this computer.
    pub(crate) fn has_remote(&self) -> bool {
        self.set.machines().len() > 1
    }
}

/// Starts reading the events of every machine of the roster into the window.
pub(super) fn listen(window: &mut Workbench, cx: &mut Context<Workbench>) {
    let ids: Vec<_> = window
        .machines
        .set
        .machines()
        .iter()
        .map(|machine| machine.id.clone())
        .collect();
    for id in ids {
        attach(window, &id, cx);
    }
}

/// The open move of the machine `id` and what hears it, whether that machine is in view or not.
pub(crate) fn moving_of<'a>(
    window: &'a mut Workbench,
    id: &MachineId,
) -> Option<(&'a mut Option<Held>, &'a mut Option<Task<()>>)> {
    if id == &window.machines.current {
        return Some((&mut window.moving, &mut window.move_updates));
    }
    let parked = window.machines.parked.get_mut(id)?;
    Some((&mut parked.moving, &mut parked.move_updates))
}

/// Gives a move the machines as they are now, the one in view being where it starts. What changes
/// them calls this: an engine that answers (its id, its name), a machine that is removed, and
/// another machine in view. That one dropped changes nothing, since its handle says so itself.
fn hand_to_moves(window: &mut Workbench) {
    window.computers = window.machines.set.computers(&window.machines.current);
}

/// Starts reading the events of the machine `id`, which the set holds, into the window.
fn attach(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    let Some(inbox) = window
        .machines
        .set
        .machine(id)
        .map(|machine| machine.events.clone())
    else {
        return;
    };
    window.machines.presences.entry(id.clone()).or_default();
    if id != &MachineId::local() {
        window
            .machines
            .parked
            .entry(id.clone())
            .or_insert_with(Parked::new);
    }
    let task = machine_task(id.clone(), inbox, cx);
    window.machines.listeners.insert(id.clone(), task);
}

/// What the machine `id` told the window.
fn apply_from(
    window: &mut Workbench,
    id: &MachineId,
    events: Vec<Event>,
    cx: &mut Context<Workbench>,
) {
    let Some(presence) = window.machines.presences.get_mut(id) else {
        // A machine that was removed while its events were on the way.
        return;
    };
    for event in &events {
        presence.apply(event);
    }
    if events
        .iter()
        .any(|event| matches!(event, Event::Connected(_)))
    {
        hand_to_moves(window);
    }
    if id == &window.machines.current {
        window.apply(events, cx);
        return;
    }
    let room = window.stage.room;
    let Roster { set, parked, .. } = &mut window.machines;
    if let (Some(parked), Some(machine)) = (parked.get_mut(id), set.machine(id)) {
        let place = TerminalPlace::new(room, &parked.stage, parked.destination);
        let shown = events
            .iter()
            .any(|event| !matches!(event, Event::Terminal(_)));
        for event in events {
            let effects = parked.state.apply(event);
            carry_out(&machine.engine, &mut parked.state, place, effects);
        }
        parked.state.draw_one_overdue_history();
        // Only the list of machines and its marks can have changed on screen.
        if shown {
            cx.notify();
        }
    }
}

/// Puts `id` in view: its workspaces, panes and everything the window keeps for them take the
/// place of the machine that was.
pub(crate) fn switch(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    if id == &window.machines.current {
        return;
    }
    let Some(mut incoming) = window.machines.parked.remove(id) else {
        return;
    };
    incoming.exchange(window);
    let left = std::mem::replace(&mut window.machines.current, id.clone());
    window.machines.parked.insert(left, incoming);
    hand_to_moves(window);
    window.menus.close();
    window.sync_web();
    window.refresh_web_addresses(cx);
    window.forget_closed_panes();
    window.restore_returned_prompts(cx);
    window.restore_failed_start(cx);
    cx.notify();
}

/// Opens a workspace of a machine, which brings the machine into view.
pub(crate) fn open_workspace(
    window: &mut Workbench,
    id: &MachineId,
    workspace_id: &str,
    cx: &mut Context<Workbench>,
) {
    switch(window, id, cx);
    window.select_workspace(workspace_id, cx);
}

/// "Try again": dials the machine now, whatever wait it is in.
pub(crate) fn try_again(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    if let Some(machine) = window.machines.set.machine(id) {
        machine.engine.try_again();
    }
    show_dialling(window, id, cx);
    cx.notify();
}

/// "Check again" beside the notice that the machine's programs stop at logout: asks the machine's
/// engine how it runs now, and its answer updates what the list says.
pub(crate) fn check_again(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    if let Some(machine) = window.machines.set.machine(id)
        && let Err(failure) = machine.engine.send(Command::LoadSupervisor)
    {
        soyeht_platform::log::failure("desktop.machine_check_failed", &failure);
    }
    cx.notify();
}

/// The person accepts the engine that answered in place of the one the machine had
/// (`machineEngineChangedConfirm`): nothing kept for the old one is used, and it is dialled.
pub(crate) fn confirm(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    let answered = window
        .machines
        .presences
        .get(id)
        .and_then(|presence| presence.changed_to().map(str::to_owned));
    if let Some(answered) = answered {
        let replaced = window.machines.set.confirm(id, &answered);
        end_moves_of(window, id, replaced.as_deref());
        show_dialling(window, id, cx);
        // What was kept for the old engine is dropped with its replica, in view or parked.
        if let Some(parked) = window.machines.parked.get_mut(id) {
            *parked = Parked::new();
        } else if id == &window.machines.current {
            Parked::new().exchange(window);
        }
        hand_to_moves(window);
    }
    cx.notify();
}

/// Ends the open moves that have the machine `id` as an end, whose engine was `replaced`: their
/// handle of it reaches the new engine, which knows nothing of them, or none once `id` is removed.
fn end_moves_of(window: &mut Workbench, id: &MachineId, replaced: Option<&str>) {
    if let Some((Some(held), _)) = moving_of(window, id) {
        // Its panes go with the old engine; the other end is told.
        held.abandon();
    }
    let Some(replaced) = replaced else {
        return;
    };
    let parked = window.machines.parked.values_mut();
    let parked = parked.map(|parked| (&mut parked.moving, &mut parked.move_updates));
    let in_view = (&mut window.moving, &mut window.move_updates);
    for (moving, updates) in std::iter::once(in_view).chain(parked) {
        if moving
            .as_mut()
            .is_some_and(|held| held.engine_changed(replaced))
        {
            (*moving, *updates) = (None, None);
        }
    }
}

/// The system woke: every route follows the rule of contract 22, section 8.
pub(super) fn check_wake(window: &mut Workbench) {
    if window.machines.clock.woke(SystemTime::now()) {
        window.machines.set.wake();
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
                .update(cx, |this, cx| apply_from(this, &id, batch, cx))
                .is_err()
            {
                break;
            }
        }
    })
}

/// Does what the replica of a machine that is not in view asks of its engine. What only the window
/// in front can do (taking the keyboard) waits until the machine is in view.
fn carry_out(engine: &Engine, state: &mut State, place: TerminalPlace, effects: Vec<Effect>) {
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
                let command = place.sized(state, command);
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

/// Sets of machines, and a window with a second one, for the tests here and of the places a
/// person clicks.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use serde_json::{Value, json};
    use soyeht_client::Snapshot;
    use soyeht_protocol::{EngineCapability, EventName};
    use std::path::PathBuf;

    /// This computer alone, with nothing to reach.
    pub(super) fn replayed() -> Set {
        let (engine, unreached) = Engine::start(PathBuf::from("no-engine.sock"));
        // Its threads stop when nobody listens: the receiver lives as long as the test.
        std::mem::forget(unreached);
        let (_, events) = async_channel::unbounded();
        Set::replay(engine, events)
    }

    /// Adds a machine reached by `ssh`, which a replayed set runs and does not save.
    pub(super) fn add_ssh(set: &mut Set) -> MachineId {
        let target = Target::parse("ana@box").unwrap();
        match set.add("box", Route::Ssh { target }) {
            Ok(id) | Err(NotAdded::Unsaved(id)) => id,
            Err(refused) => panic!("{refused:?}"),
        }
    }

    fn typed<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    /// An engine that lists one workspace, at a folder that is not on this computer, with the
    /// pane `t` of `mode`.
    pub(crate) fn snapshot(mode: &str) -> Snapshot {
        Snapshot {
            workspaces: vec![typed(json!({
                "workspaceId": "w", "name": "w", "path": "/not-here/work", "layout": {}
            }))],
            panes: vec![typed(json!({
                "paneId": "t", "workspaceId": "w", "name": "t", "cwd": "/not-here/work",
                "mode": mode, "state": "idle", "source": "none", "confidence": 0.0,
                "phrase": "", "generation": 1, "cols": 80, "rows": 24, "record": false
            }))],
            ..Snapshot::default()
        }
    }

    /// What the engine of the machine in view tells the window.
    pub(crate) fn tell(window: &mut Workbench, events: Vec<Event>, cx: &mut Context<Workbench>) {
        let machine = window.machines.current.clone();
        apply_from(window, &machine, events, cx);
    }

    /// What the engine of this computer tells the window, whichever machine is in view.
    pub(crate) fn tell_local(
        window: &mut Workbench,
        events: Vec<Event>,
        cx: &mut Context<Workbench>,
    ) {
        apply_from(window, &MachineId::local(), events, cx);
    }

    /// The engine of the machine in view asks for the person's code, and tells the window of the
    /// device `d` it paired, which is news, of the request `r` that waits, and that its tailnet
    /// changed.
    pub(crate) fn tell_of_devices(window: &mut Workbench, cx: &mut Context<Workbench>) {
        let told = |name, params| Event::Notification { name, params };
        let code = Snapshot {
            capabilities: vec![json!(EngineCapability::PairingCode)],
            ..snapshot("terminal")
        };
        let paired = json!({ "eventId": "1", "at": "now", "device": {
            "deviceId": "d", "name": "Tablet", "fingerprint": "f", "revoked": false,
            "addedAt": "2026-12-22T10:00:00Z", "node": "tablet.example" } });
        let requested = json!({ "eventId": "2", "at": "now", "requestId": "r",
            "deviceName": "Phone", "fingerprint": "e" });
        let changed = json!({ "tailnetChanged": true, "tailnetName": "other.example",
            "tailnetPin": "pin" });
        let events = vec![
            Event::Connected(code),
            told(EventName::DevicePaired, paired),
            told(EventName::DevicePairRequested, requested),
            told(EventName::DevicePairTailnetChanged, changed),
        ];
        tell(window, events, cx);
    }

    /// The event of an engine that says its machine runs `system`.
    pub(crate) fn runs(system: &str) -> Event {
        Event::Machine(typed(json!({ "name": "box", "system": system })))
    }

    /// Draws the window and says whether something drawn carries `selector`.
    pub(crate) fn draws(
        cx: &mut gpui::TestAppContext,
        workbench: &gpui::Entity<Workbench>,
        selector: &'static str,
    ) -> bool {
        draw(cx, workbench).debug_bounds(selector).is_some()
    }

    /// Draws the window.
    pub(crate) fn draw<'a>(
        cx: &'a mut gpui::TestAppContext,
        workbench: &gpui::Entity<Workbench>,
    ) -> &'a mut gpui::VisualTestContext {
        struct Root(gpui::Entity<Workbench>);
        impl gpui::Render for Root {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                _: &mut Context<Self>,
            ) -> impl gpui::IntoElement {
                self.0.clone()
            }
        }
        let workbench = workbench.clone();
        let (_, window) = cx.add_window_view(|_, _| Root(workbench));
        window.run_until_parked();
        window
    }

    /// A window that has this computer and a machine reached by `ssh`, which runs Linux, with the
    /// latter in view when `remote`. The machine in view lists the terminal pane `t`
    /// (`snapshot`).
    pub(crate) fn window(cx: &mut gpui::TestAppContext, remote: bool) -> gpui::Entity<Workbench> {
        use gpui::AppContext;
        let mut set = replayed();
        let ssh = add_ssh(&mut set);
        let workbench = cx.new(|cx| {
            let mut workbench = Workbench::new(set, cx);
            // GPUI's test scheduler fails when an engine's own thread wakes a task of the window.
            workbench.machines.listeners.clear();
            workbench
        });
        let mut told = vec![Event::Connected(snapshot("terminal"))];
        if remote {
            told.push(runs("linux"));
        }
        let in_view = if remote { ssh } else { MachineId::local() };
        workbench.update(cx, |this, cx| {
            switch(this, &in_view, cx);
            tell(this, told, cx);
        });
        workbench
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_client::machines::Status;

    fn alone() -> Roster {
        Roster::new(testing::replayed())
    }

    #[test]
    fn a_window_with_no_other_machine_has_this_computer_in_view_and_no_machine_button() {
        let roster = alone();
        assert!(!roster.has_remote());
        assert!(roster.in_view_is_local());
        assert_eq!(roster.in_view_name(), "This computer");
        let rows = roster.rows(None);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].in_view && rows[0].target.is_none());
        assert_eq!(rows[0].presence.status(), &Status::Connecting);
        assert!(roster.engine().is_some() && roster.local_engine().is_some());
    }

    #[test]
    fn what_belongs_to_this_computer_goes_to_its_engine_whichever_machine_is_in_view() {
        let mut roster = alone();
        roster.current = testing::add_ssh(&mut roster.set);
        let (in_view, local) = (roster.engine().unwrap(), roster.local_engine().unwrap());
        assert!(!std::ptr::eq(in_view, local));
        assert!(!roster.in_view_is_local());
    }

    #[test]
    fn a_machine_that_could_not_be_saved_is_taken_out_again_and_the_answer_says_so() {
        // A replayed set writes nothing, so `Set::add` answers `NotAdded::Unsaved` for each.
        let mut roster = alone();
        let target = Target::parse("ana@box").unwrap();
        assert_eq!(roster.keep("box", target), Err(MACHINE_NOT_SAVED));
        assert!(!roster.has_remote());
    }

    #[gpui::test]
    fn a_terminal_opened_on_a_machine_that_is_not_in_view_has_the_room_of_the_window(
        cx: &mut gpui::TestAppContext,
    ) {
        let workbench = testing::window(cx, true);
        testing::draw(cx, &workbench);
        workbench.update(cx, |this, _| {
            let room = this.stage.room;
            let local = MachineId::local();
            let parked = this.machines.parked.get_mut(&local).unwrap();
            assert!(parked.stage.room.is_none(), "it was never drawn");
            let connected = Event::Connected(testing::snapshot("terminal"));
            parked.state.apply(connected);
            let workspace = parked.state.selected_workspace().unwrap();
            let workspace_id = workspace.workspace_id.clone();
            parked.state.expect_open(7, &workspace_id);
            let place = TerminalPlace::new(room, &parked.stage, parked.destination);
            let shell = parked
                .state
                .open_pane_request(workspace_id.clone(), None, None, 7);
            let asked = |command| match command {
                Command::CreateTerminal { size, .. } => size,
                _ => None,
            };
            let there = asked(place.sized(&parked.state, shell.clone()));
            // The machine in view has the same panes, and asks for the size they are drawn at.
            this.state.expect_open(7, &workspace_id);
            let here = asked(this.sized(shell));
            assert!(here.is_some());
            assert_eq!(there, here);
        });
    }

    #[test]
    fn only_a_machine_reached_by_ssh_is_in_view_by_ssh() {
        let mut roster = alone();
        let ssh = testing::add_ssh(&mut roster.set);
        assert!(!roster.in_view_by_ssh(), "it is there and not in view");
        roster.current = ssh;
        assert!(roster.in_view_by_ssh());
    }
}
