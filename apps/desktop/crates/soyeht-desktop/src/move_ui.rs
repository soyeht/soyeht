//! What the window does for "Move to..." (contract 26, section 10.2): it holds the move the
//! client holds (`soyeht_client::move::Held`, which owns every rule and runs in tests without a
//! window), starts the task that hears the carrier, and draws. The machine in view is where a move
//! starts, and the other machines of the window are where it can go (`Workbench::computers`). The
//! move stays with the machine it started from when another comes into view.

use crate::workbench::{Workbench, machines};
use gpui::Context;
pub(crate) use soyeht_client::r#move::{Act, Computers};
use soyeht_client::r#move::{Action, Held, Update, begin};
use soyeht_client::{State, machines::MachineId};
use soyeht_protocol::Pane;

/// Changes the open move of `machine`, if it has one; the change says the move is over with, and
/// the window forgets it.
fn with_held(
    window: &mut Workbench,
    machine: &MachineId,
    cx: &mut Context<Workbench>,
    change: impl FnOnce(&mut Held) -> bool,
) {
    let Some((moving, updates)) = machines::moving_of(window, machine) else {
        return;
    };
    if let Some(held) = moving {
        if change(held) {
            *moving = None;
            *updates = None;
        }
        cx.notify();
    }
}

/// What a press on the sheet does to the window. "Try again" on a sheet that is over with, because
/// a computer it lists changed its engine or was removed, opens another over the computers as they
/// are, or none when no other is left.
pub(crate) fn act(window: &mut Workbench, act: Act, cx: &mut Context<Workbench>) {
    let machine = window.machines.in_view().clone();
    let mut again = None;
    let mut remembered = None;
    with_held(window, &machine, cx, |held| {
        let over = held.press(act);
        if over {
            if matches!(act, Act::Back | Act::StopAndMove) {
                again = Some(held.sheet.pane_id.clone());
            } else {
                remembered = held.paused_choice();
            }
        }
        over
    });
    if let Some((move_id, choice)) = remembered {
        window.state.remember_move_choice(&move_id, choice);
    }
    if let Some(pane) = again {
        open(window, &pane, cx);
    }
}

/// Whether the sheet is on screen with no other sheet over it: the keys are its own then, and none
/// reaches a pane under it.
pub(crate) fn has_keys(window: &Workbench) -> bool {
    window.moving.as_ref().is_some_and(|held| held.shown)
        && !window.state.pairing.shown()
        && window.machines.adding().is_none()
        && !window.uninstall.shown()
        && !crate::avatar_settings_ui::shown(window)
}

/// Whether `key` closes the sheet: Escape, and Return while it asks before a release, which leaves the
/// move as it is. A release cannot be undone, so it takes a press on its own button.
pub(crate) fn closes(window: &Workbench, key: &str) -> bool {
    key == "escape" || (key == "enter" && release_question(window).is_some())
}

/// The row "Move to..." of the pane's menu: whether it works, and why not.
pub(crate) fn entry(window: &Workbench, pane: &Pane) -> soyeht_client::r#move::menu::Entry {
    soyeht_client::r#move::pane_entry(
        &window.state,
        &window.computers,
        window.moving.as_ref(),
        pane,
    )
}

/// The moves this window drives, from whichever machine, for the banner of either end not to call
/// one unfinished. One that is paused on a machine that is not in view waits for a person who does
/// not see its sheet, so it is not one of them: the banner says that it did not finish.
pub(crate) fn driven(window: &Workbench) -> Vec<&str> {
    let parked = window.machines.parked_moves();
    let parked = parked.filter(|held| !held.is_paused());
    let all = window.moving.iter().chain(parked);
    all.filter_map(Held::move_id).collect()
}

/// "Move to...": the sheet opens over the pane, and every other computer is asked whether the
/// session can move to it. With a move already open, its sheet is shown instead.
pub(crate) fn open(window: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if begin_held(window, cx, |state, computers, deliver| {
        Held::open(state, computers, pane_id, deliver)
    }) || window.moving.is_some()
    {
        window.close_menu(cx);
    }
}

/// The banner of a move that did not finish asked to finish it, or to cancel it: the sheet
/// opens on the move over the computer that holds its other end. With a move already open (one the
/// person hid behind its chip), that move's sheet is shown instead and this one waits.
pub(crate) fn decide_unfinished(
    window: &mut Workbench,
    move_id: &str,
    decision: Action,
    cx: &mut Context<Workbench>,
) {
    begin_held(window, cx, |state, computers, deliver| {
        Held::over_unfinished(state, computers, (move_id, decision), deliver)
    });
}

/// "Bring it back" on the record of a pane: the sheet opens on the move, over the computer the
/// session went to, and cancels it. With a move already open, that move's sheet is shown instead.
pub(crate) fn bring_back(window: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    begin_held(window, cx, |state, computers, deliver| {
        Held::bringing_back(state, computers, pane_id, deliver)
    });
}

/// "Release it here anyway" on the record of a pane whose session went to a computer that is no
/// machine of the window: the sheet opens on the move and asks first.
pub(crate) fn release(window: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    begin_held(window, cx, |state, computers, deliver| {
        Held::releasing(state, computers, pane_id, deliver)
    });
}

/// The question the sheet on screen asks before a release, when it asks one.
pub(crate) fn release_question(window: &Workbench) -> Option<String> {
    let held = window.moving.as_ref().filter(|held| held.shown)?;
    held.release_question(&window.computers)
}

/// What the carrier of the move of `machine` tells. A move the person closed the sheet of is not there
/// any more, and nothing brings its sheet back: its pane shows the move from what the engines say.
pub(crate) fn hear(
    window: &mut Workbench,
    machine: &MachineId,
    update: Update,
    cx: &mut Context<Workbench>,
) {
    with_held(window, machine, cx, |held| held.told(update));
}

/// Holds the move `made` makes in the window, unless one is open (which is shown), and hears its
/// carrier. `true` when a move began.
fn begin_held(
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
    made: impl FnOnce(&State, &Computers, Box<dyn Fn(Update) + Send + Sync>) -> Option<Held>,
) -> bool {
    let (sender, updates) = async_channel::unbounded();
    let (state, computers) = (&window.state, &window.computers);
    let began = begin(&mut window.moving, || {
        made(
            state,
            computers,
            Box::new(move |update| {
                // ignored: the window closed, and nobody is left to hear the move.
                sender.try_send(update).unwrap_or_default();
            }),
        )
    });
    if began {
        let machine = window.machines.in_view().clone();
        window.move_updates = Some(cx.spawn(async move |window, cx| {
            while let Ok(update) = updates.recv().await {
                if window
                    .update(cx, |window, cx| hear(window, &machine, update, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    cx.notify();
    began
}
