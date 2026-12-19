//! What the window does for "Move to..." (contract 26, section 10.2): it holds the move the
//! client holds (`soyeht_client::move::Held`, which owns every rule and runs in tests without a
//! window), starts the thread that hears the carrier, and draws. The window holds one engine, the
//! one on this computer, until the machines of contract 22 add the others: `computers` lists them
//! and the row of the pane's menu says so when there are none.

use crate::workbench::Workbench;
use gpui::Context;
use soyeht_client::State;
pub(crate) use soyeht_client::r#move::{Act, Computers};
use soyeht_client::r#move::{Action, Held, Update, begin};
use soyeht_protocol::Pane;

/// Changes the move of the window, if it has one; the change says the move is over with, and the
/// window forgets it.
fn with_held(
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
    change: impl FnOnce(&mut Held) -> bool,
) {
    if let Some(held) = window.moving.as_mut() {
        if change(held) {
            window.moving = None;
            window.move_updates = None;
        }
        cx.notify();
    }
}

/// What a press on the sheet does to the window.
pub(crate) fn act(window: &mut Workbench, act: Act, cx: &mut Context<Workbench>) {
    let finds_again = finds_again(window);
    with_held(window, cx, |held| held.press(act, finds_again));
}

/// Whether the person can find the window's move again once its sheet is closed.
fn finds_again(window: &Workbench) -> bool {
    window.moving.as_ref().is_some_and(|held| {
        held.move_id().is_some_and(|id| {
            soyeht_client::r#move::finds_again(
                &window.state,
                &window.computers,
                &held.sheet.pane_id,
                id,
            )
        })
    })
}

/// Whether the sheet refuses `act` now, for its X to be drawn dimmed as the press ignores it.
pub(crate) fn refuses(window: &Workbench, act: Act) -> bool {
    window
        .moving
        .as_ref()
        .is_some_and(|held| held.refuses(act, finds_again(window)))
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

/// The move this window drives, for the banner not to call it unfinished.
pub(crate) fn driven(window: &Workbench) -> Vec<&str> {
    window.moving.iter().filter_map(Held::move_id).collect()
}

/// "Move to...": the sheet opens over the pane, and every other computer is asked whether the
/// session can move to it. With a move already open, its sheet is shown instead.
pub(crate) fn open(window: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if begin_held(window, cx, |state, computers, deliver| {
        Held::open(state, computers, pane_id, deliver)
    }) || window.moving.is_some()
    {
        window.menus.close();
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
        window.move_updates = Some(cx.spawn(async move |window, cx| {
            while let Ok(update) = updates.recv().await {
                if window
                    .update(cx, |window, cx| {
                        with_held(window, cx, |held| held.told(update));
                    })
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
