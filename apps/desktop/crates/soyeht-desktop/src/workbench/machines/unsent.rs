//! What the replicas of every machine hold that no engine has (`quit_rule`): for a quit, and for
//! what takes a machine's replica away.

use super::{MachineId, unseen};
use crate::{layout_edit::TerminalPlace, workbench::Workbench};
use soyeht_client::quit_rule::{self, Quit, UnsentFile};
use soyeht_protocol::client_policy::{MACHINE_CHANGE_UNSENT_LOSS, MACHINE_REMOVE_UNSENT_LOSS};

/// The files of the machine `id` whose last changes only this app has.
fn of(window: &Workbench, id: &MachineId) -> Vec<UnsentFile> {
    let state = if id == window.machines.in_view() {
        Some(&window.state)
    } else {
        window.machines.parked.get(id).map(|parked| &parked.state)
    };
    state
        .map(|state| state.editors.unsent())
        .unwrap_or_default()
}

/// Those of every machine.
pub(in crate::workbench) fn all(window: &Workbench) -> Vec<UnsentFile> {
    let parked = window.machines.parked.values();
    let parked = parked.flat_map(|parked| parked.state.editors.unsent());
    window
        .state
        .editors
        .unsent()
        .into_iter()
        .chain(parked)
        .collect()
}

/// Sends what waits on the machine `id`, keeping what is refused until [`end_quit`].
pub(super) fn send(window: &mut Workbench, id: &MachineId) {
    if id == window.machines.in_view() {
        let effects = window.state.editors.send_for_quit();
        window.run_effects(effects);
        return;
    }
    let room = window.stage.room;
    let super::Roster { set, parked, .. } = &mut window.machines;
    if let (Some(parked), Some(machine)) = (parked.get_mut(id), set.machine(id)) {
        let effects = parked.state.editors.send_for_quit();
        let place = TerminalPlace::new(room, &parked.stage, parked.destination);
        unseen::carry_out(&machine.engine, &mut parked.state, place, effects);
    }
}

pub(in crate::workbench) fn send_all(window: &mut Workbench) {
    let parked = window.machines.parked.keys().cloned();
    let ids: Vec<MachineId> = std::iter::once(window.machines.current.clone())
        .chain(parked.filter(|id| *id != window.machines.current))
        .collect();
    for id in ids {
        send(window, &id);
    }
}

/// The app stays open: what is refused from now on is treated as ever.
pub(in crate::workbench) fn end_quit(window: &mut Workbench) {
    window.state.editors.end_quit();
    for parked in window.machines.parked.values_mut() {
        parked.state.editors.end_quit();
    }
}

/// The machine whose removal waited for those sends stays after all: what is refused from now on
/// is treated as ever, unless a quit is still being decided.
pub(super) fn removal_off(window: &mut Workbench) {
    if window.quit.rule == Quit::Open {
        end_quit(window);
    }
}

/// Whether a send may still bring one of the files of the machine `id` to its engine.
pub(super) fn may_arrive_from(window: &Workbench, id: &MachineId) -> bool {
    of(window, id).iter().any(|file| file.may_arrive)
}

/// What is lost with the replica of the machine `id` by removing it; `None` when nothing is.
pub(crate) fn removal_note(window: &Workbench, id: &MachineId) -> Option<String> {
    note(window, id, MACHINE_REMOVE_UNSENT_LOSS)
}

/// And by going on with the engine that answered in place of its own.
pub(crate) fn change_note(window: &Workbench, id: &MachineId) -> Option<String> {
    note(window, id, MACHINE_CHANGE_UNSENT_LOSS)
}

fn note(window: &Workbench, id: &MachineId, loss: &str) -> Option<String> {
    quit_rule::sentence(&of(window, id)).map(|said| format!("{said} {loss}"))
}

/// The second press of "go on with the new engine" waits for this key while the machine holds
/// text that would be lost.
pub(crate) fn change_key(id: &MachineId) -> String {
    format!("{} change-engine", id.as_str())
}
