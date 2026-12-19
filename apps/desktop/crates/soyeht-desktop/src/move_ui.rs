//! What the window keeps of "Move to..." (contract 26, section 10.2): the sheet while it is open,
//! the carrier thread that runs behind it, and the computers the session could move to. The rules
//! of the sheet are `soyeht_client::move::Sheet`'s; this file only holds it, forwards the person's
//! choices to the [`Mover`] and applies what the mover tells.
//!
//! The window holds one engine, the one on this computer, so it knows no other computer yet
//! (contract 22, slice F4 adds them to the window): `computers` is empty, and the row of the pane's
//! menu says so. Everything that follows runs for each computer the window is given.

use crate::workbench::Workbench;
use gpui::{Context, Task};
use soyeht_client::r#move::{
    Action, Ended, Mover, Readiness, Sheet, Side, Stage, Update,
    menu::{self, Entry, Facts},
};
use soyeht_protocol::{MovePeer, MoveSide, MoveState, Pane, PaneMode};
use std::sync::Arc;

/// Another computer, or this one: how it says it is to the other end, and its engine.
#[derive(Clone)]
pub(crate) struct Computer {
    pub peer: MovePeer,
    pub machine: Arc<dyn soyeht_client::r#move::Machine + Send>,
}

impl Computer {
    pub(crate) fn side(&self) -> Side {
        Side {
            machine: Arc::clone(&self.machine),
            peer: self.peer.clone(),
        }
    }

    /// Whether its engine offers `session-move`.
    fn offers_move(&self) -> bool {
        self.machine
            .capabilities()
            .iter()
            .any(|capability| capability.as_str() == Some("session-move"))
    }
}

/// The computers the window can reach: this one, and the others.
#[derive(Clone, Default)]
pub(crate) struct Computers {
    pub this: Option<Computer>,
    pub others: Vec<Computer>,
}

impl Computers {
    /// The others a session can move to: this computer must offer it too.
    pub(crate) fn targets(&self) -> Vec<&Computer> {
        match &self.this {
            Some(this) if this.offers_move() => self
                .others
                .iter()
                .filter(|other| other.offers_move())
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// An open move of this window: the sheet that shows it and the thread that carries it.
pub(crate) struct MoveUi {
    pub sheet: Sheet,
    /// The sheet is on screen. A move whose sheet the person closed goes on, with its chip on the
    /// pane's header, until it ends.
    pub shown: bool,
    /// What the sheet calls the pane.
    pub pane_name: String,
    /// `None` in a replay, which has no engine to move between.
    mover: Option<Mover>,
    _updates: Option<Task<()>>,
}

impl MoveUi {
    /// A sheet that only shows `sheet`, for a replay.
    pub(crate) fn shown(sheet: Sheet, pane_name: &str) -> Self {
        Self {
            sheet,
            shown: true,
            pane_name: pane_name.to_owned(),
            mover: None,
            _updates: None,
        }
    }

    /// What a press on the sheet does to it. `true` when the move is over with, and the window
    /// forgets it.
    fn apply(&mut self, act: Act) -> bool {
        let sheet = &mut self.sheet;
        match act {
            Act::Show(shown) => self.shown = shown,
            // Before "Move" the sheet ends; after, the move goes on behind the chip.
            Act::Close if matches!(sheet.stage, Stage::Moving { .. }) => self.shown = false,
            Act::Close => return true,
            // Before "Move" it closes the sheet; while the move runs it cancels it.
            Act::Cancel => match (&sheet.stage, &self.mover) {
                (Stage::Moving { .. }, Some(mover)) => mover.cancel(),
                _ => return true,
            },
            Act::Computer(index) => sheet.choose(index),
            Act::Project(index) => sheet.choose_project(index),
            Act::CheckAgain => {
                for candidate in &mut sheet.candidates {
                    if candidate.readiness == Readiness::Failed {
                        candidate.readiness = Readiness::Checking;
                    }
                }
                if let Some(mover) = &self.mover {
                    mover.check(&sheet.pane_id);
                }
            }
            Act::SameRepository => sheet.confirm_same_repository = !sheet.confirm_same_repository,
            Act::StopTurn => sheet.stop_turn = !sheet.stop_turn,
            Act::Continue(continue_work) => sheet.continue_work = continue_work,
            Act::Start => {
                if let Some((index, choice)) = sheet.choice() {
                    sheet.begin();
                    if let Some(mover) = &self.mover {
                        mover.run(index, choice);
                    }
                }
            }
            // "Try again" and "Choose another computer": the first page again.
            Act::Back => sheet.stage = Stage::Choosing,
            Act::Decide(action) => {
                if let Some((index, move_id, choice, decision)) = sheet.deciding(action) {
                    sheet.begin();
                    if let Some(mover) = &self.mover {
                        mover.finish(index, &move_id, choice, decision);
                    }
                }
            }
        }
        false
    }
}

/// What the person presses on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// The chip of the pane shows the sheet again, or the sheet is put away behind it.
    Show(bool),
    Close,
    Cancel,
    Computer(usize),
    Project(usize),
    /// A computer that did not answer is asked again.
    CheckAgain,
    SameRepository,
    StopTurn,
    /// "After the move": continue the work (true) or wait (false).
    Continue(bool),
    Start,
    Back,
    /// A button of the last page: Finish, Cancel the move, Release it here anyway.
    Decide(Action),
}

/// Changes the sheet of the window, if it has one; `ended` says the move is over with, and the
/// window forgets it.
fn with_ui(
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
    change: impl FnOnce(&mut MoveUi) -> bool,
) {
    if let Some(ui) = window.moving.as_mut() {
        if change(ui) {
            window.moving = None;
        }
        cx.notify();
    }
}

/// What a press on the sheet does to the window.
pub(crate) fn act(window: &mut Workbench, act: Act, cx: &mut Context<Workbench>) {
    with_ui(window, cx, |ui| ui.apply(act));
}

/// The row "Move to..." of the pane's menu: whether it works, and why not.
pub(crate) fn entry(window: &Workbench, pane: &Pane) -> Entry {
    let record = window.state.move_record(&pane.pane_id);
    let sheet_open = window
        .moving
        .as_ref()
        .is_some_and(|ui| ui.sheet.pane_id == pane.pane_id);
    let running = pane
        .r#move
        .as_ref()
        .is_some_and(|held| !matches!(held.state, MoveState::Committed | MoveState::Started));
    menu::entry(Facts {
        agent: pane.mode == PaneMode::Agent,
        moved_to: record.as_ref().map(|record| record.peer.name.as_str()),
        moving: sheet_open || running,
        computers: window.computers.targets().len(),
        connected: window.state.connection == soyeht_client::Connection::Connected,
    })
}

/// The move this window drives, for the banner not to call it unfinished.
pub(crate) fn driven(window: &Workbench) -> Vec<&str> {
    window
        .moving
        .iter()
        .filter_map(|ui| ui.sheet.move_id.as_deref())
        .collect()
}

/// "Move to...": the sheet opens over the pane, and every other computer is asked whether the
/// session can move to it.
pub(crate) fn open(window: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if window.moving.is_some() {
        act(window, Act::Show(true), cx);
        return;
    }
    let targets: Vec<Computer> = window.computers.targets().into_iter().cloned().collect();
    let Some(pane) = window.state.pane(pane_id) else {
        return;
    };
    let sheet = Sheet::new(pane_id, &harness_name(window, pane), &names(&targets));
    begin(
        window,
        sheet,
        &pane.name.clone(),
        &targets,
        cx,
        |mover, sheet| mover.check(&sheet.pane_id),
    );
    window.menus.close();
}

/// The banner of a move that did not finish asked to finish it, or to cancel it: the sheet
/// opens on the move over the computer that holds its other end.
pub(crate) fn decide_unfinished(
    window: &mut Workbench,
    move_id: &str,
    decision: Action,
    cx: &mut Context<Workbench>,
) {
    let targets: Vec<Computer> = window.computers.targets().into_iter().cloned().collect();
    let found = window
        .state
        .unfinished_moves(&[])
        .into_iter()
        .find(|open| open.move_id == move_id && open.side == MoveSide::Source);
    let Some((pane_id, peer)) = found.and_then(|open| Some((open.pane_id?, open.peer?))) else {
        return;
    };
    let Some(index) = targets
        .iter()
        .position(|other| other.peer.engine_id == peer.engine_id)
    else {
        return;
    };
    let Some(pane) = window.state.pane(&pane_id) else {
        return;
    };
    let harness = harness_name(window, pane);
    let sheet = Sheet::over_open_move(&pane_id, &harness, &names(&targets), index, move_id);
    begin(
        window,
        sheet,
        &pane.name.clone(),
        &targets,
        cx,
        |mover, sheet| {
            if let Some((index, move_id, choice, decision)) = sheet.deciding(decision) {
                mover.finish(index, &move_id, choice, decision);
            }
        },
    );
}

/// The engine ids and names of the computers, as the sheet lists them.
fn names(targets: &[Computer]) -> Vec<(String, String)> {
    targets
        .iter()
        .map(|other| (other.peer.engine_id.clone(), other.peer.name.clone()))
        .collect()
}

/// Starts the carrier for `sheet` over `targets`, tells it what to do first, and keeps the sheet.
fn begin(
    window: &mut Workbench,
    sheet: Sheet,
    pane_name: &str,
    targets: &[Computer],
    cx: &mut Context<Workbench>,
    first: impl FnOnce(&Mover, &Sheet),
) {
    let Some(this) = window.computers.this.clone() else {
        return;
    };
    let (sender, updates) = async_channel::unbounded();
    let mover = Mover::open(
        this.side(),
        targets.iter().map(Computer::side).collect(),
        move |update| {
            // ignored: the window closed, and nobody is left to hear the move.
            sender.try_send(update).unwrap_or_default();
        },
    );
    first(&mover, &sheet);
    let mut ui = MoveUi::shown(sheet, pane_name);
    ui._updates = Some(cx.spawn(async move |window, cx| {
        while let Ok(update) = updates.recv().await {
            if window
                .update(cx, |window, cx| told(window, update, cx))
                .is_err()
            {
                break;
            }
        }
    }));
    ui.mover = Some(mover);
    window.moving = Some(ui);
    cx.notify();
}

/// What the carrier tells. A move whose sheet is closed that ends otherwise than moved opens it
/// again: the person has to read what happened.
fn told(window: &mut Workbench, update: Update, cx: &mut Context<Workbench>) {
    with_ui(window, cx, |ui| {
        ui.sheet.apply(update);
        let Stage::Ended(ended) = &ui.sheet.stage else {
            return false;
        };
        let gone = !ui.shown && matches!(ended, Ended::Moved(_));
        ui.shown = ui.shown || !gone;
        gone
    });
}

/// The harness of a pane as the person knows it.
fn harness_name(window: &Workbench, pane: &Pane) -> String {
    let current = pane
        .agent
        .as_ref()
        .map(|agent| agent.harness.as_str())
        .unwrap_or_default();
    soyeht_client::harness_picker::chip_title(
        window.state.harnesses(),
        current,
        None,
        Some(&pane.name),
    )
    .0
}
