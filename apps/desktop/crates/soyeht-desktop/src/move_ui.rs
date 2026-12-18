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
    Action, Mover, Readiness, Sheet, Side, Stage, Update,
    menu::{self, Entry, Facts},
};
use soyeht_protocol::{MovePeer, MoveSide, Pane, PaneMode};
use std::sync::Arc;

/// Another computer, or this one: how it says it is to the other end, and its engine.
#[derive(Clone)]
pub(crate) struct Computer {
    pub peer: MovePeer,
    pub machine: Arc<dyn soyeht_client::r#move::Machine + Send>,
}

impl Computer {
    fn side(&self) -> Side {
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
}

impl Workbench {
    /// The row "Move to..." of the pane's menu: whether it works, and why not.
    pub(crate) fn move_entry(&self, pane: &Pane) -> Entry {
        let record = self.state.move_record(&pane.pane_id);
        menu::entry(Facts {
            agent: pane.mode == PaneMode::Agent,
            moved_to: record.as_ref().map(|record| record.peer.name.as_str()),
            moving: self
                .moving
                .as_ref()
                .is_some_and(|ui| ui.sheet.pane_id == pane.pane_id)
                || pane.r#move.as_ref().is_some_and(|held| {
                    !matches!(
                        held.state,
                        soyeht_protocol::MoveState::Committed | soyeht_protocol::MoveState::Started
                    )
                }),
            computers: self.computers.targets().len(),
            connected: self.state.connection == soyeht_client::Connection::Connected,
        })
    }

    /// "Move to...": the sheet opens over the pane, and every other computer is asked whether the
    /// session can move to it.
    pub(crate) fn open_move_sheet(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if self.moving.is_some() {
            self.show_move_sheet(true, cx);
            return;
        }
        let (Some(pane), Some(this)) = (self.state.pane(pane_id), self.computers.this.clone())
        else {
            return;
        };
        let targets: Vec<Computer> = self.computers.targets().into_iter().cloned().collect();
        let harness = self.harness_name(pane);
        let names: Vec<(String, String)> = targets
            .iter()
            .map(|other| (other.peer.engine_id.clone(), other.peer.name.clone()))
            .collect();
        let pane_name = pane.name.clone();
        let mut ui = MoveUi::shown(Sheet::new(pane_id, &harness, &names), &pane_name);
        let (sender, updates) = async_channel::unbounded();
        let mover = Mover::open(
            this.side(),
            targets.iter().map(Computer::side).collect(),
            move |update| {
                // ignored: the window closed, and nobody is left to hear the move.
                sender.try_send(update).unwrap_or_default();
            },
        );
        mover.check(pane_id);
        ui._updates = Some(self.listen_to_mover(updates, cx));
        ui.mover = Some(mover);
        self.moving = Some(ui);
        self.menus.close();
        cx.notify();
    }

    /// The banner of a move that did not finish asked to finish it, or to cancel it: the sheet
    /// opens on the move over the computer that holds its other end.
    pub(crate) fn decide_unfinished(
        &mut self,
        move_id: &str,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self
            .state
            .unfinished_moves(&[])
            .into_iter()
            .find(|open| open.move_id == move_id && open.side == MoveSide::Source)
        else {
            return;
        };
        let (Some(pane_id), Some(peer), Some(this)) =
            (open.pane_id, open.peer, self.computers.this.clone())
        else {
            return;
        };
        let targets: Vec<Computer> = self.computers.targets().into_iter().cloned().collect();
        let Some(index) = targets
            .iter()
            .position(|other| other.peer.engine_id == peer.engine_id)
        else {
            return;
        };
        let Some(pane) = self.state.pane(&pane_id) else {
            return;
        };
        let harness = self.harness_name(pane);
        let names: Vec<(String, String)> = targets
            .iter()
            .map(|other| (other.peer.engine_id.clone(), other.peer.name.clone()))
            .collect();
        let sheet = Sheet::over_open_move(&pane_id, &harness, &names, index, move_id);
        let mut ui = MoveUi::shown(sheet, &pane.name.clone());
        let (sender, updates) = async_channel::unbounded();
        let mover = Mover::open(
            this.side(),
            targets.iter().map(Computer::side).collect(),
            move |update| {
                // ignored: the window closed, and nobody is left to hear the move.
                sender.try_send(update).unwrap_or_default();
            },
        );
        if let Some((index, move_id, choice, decision)) = ui.sheet.deciding(action) {
            mover.finish(index, &move_id, choice, decision);
        }
        ui._updates = Some(self.listen_to_mover(updates, cx));
        ui.mover = Some(mover);
        self.moving = Some(ui);
        cx.notify();
    }

    fn listen_to_mover(
        &self,
        updates: async_channel::Receiver<Update>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |this, cx| this.apply_move_update(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    /// What the carrier tells. A move whose sheet is closed that ends otherwise than moved opens
    /// it again: the person has to read what happened.
    fn apply_move_update(&mut self, update: Update, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        ui.sheet.apply(update);
        if let Stage::Ended(ended) = &ui.sheet.stage {
            let moved = matches!(ended, soyeht_client::r#move::Ended::Moved(_));
            if !ui.shown && moved {
                self.moving = None;
            } else {
                ui.shown = true;
            }
        }
        cx.notify();
    }

    pub(crate) fn show_move_sheet(&mut self, shown: bool, cx: &mut Context<Self>) {
        if let Some(ui) = self.moving.as_mut() {
            ui.shown = shown;
            cx.notify();
        }
    }

    /// The move this window drives, for the banner not to call it unfinished.
    pub(crate) fn driven_moves(&self) -> Vec<&str> {
        self.moving
            .iter()
            .filter_map(|ui| ui.sheet.move_id.as_deref())
            .collect()
    }

    /// The person closed the sheet. Before "Move" that ends it; after, the move goes on behind
    /// the chip, and once it ended the sheet is done with.
    pub(crate) fn close_move_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        match ui.sheet.stage {
            Stage::Moving { .. } => ui.shown = false,
            _ => self.moving = None,
        }
        cx.notify();
    }

    /// "Cancel": before "Move" it closes the sheet; while the move runs it cancels it.
    pub(crate) fn cancel_move(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_ref() else {
            return;
        };
        match (&ui.sheet.stage, &ui.mover) {
            (Stage::Moving { .. }, Some(mover)) => mover.cancel(),
            _ => self.moving = None,
        }
        cx.notify();
    }

    pub(crate) fn choose_move_computer(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(ui) = self.moving.as_mut() {
            ui.sheet.choose(index);
            cx.notify();
        }
    }

    pub(crate) fn choose_move_project(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(ui) = self.moving.as_mut() {
            ui.sheet.choose_project(index);
            cx.notify();
        }
    }

    /// A computer that did not answer is asked again.
    pub(crate) fn check_move_again(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        for candidate in &mut ui.sheet.candidates {
            if candidate.readiness == Readiness::Failed {
                candidate.readiness = Readiness::Checking;
            }
        }
        if let Some(mover) = &ui.mover {
            mover.check(&ui.sheet.pane_id);
        }
        cx.notify();
    }

    /// The choices of the sheet that are switches.
    pub(crate) fn toggle_move(&mut self, toggle: Toggle, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        let sheet = &mut ui.sheet;
        match toggle {
            Toggle::SameRepository => {
                sheet.confirm_same_repository = !sheet.confirm_same_repository
            }
            Toggle::StopTurn => sheet.stop_turn = !sheet.stop_turn,
            Toggle::Continue(continue_work) => sheet.continue_work = continue_work,
        }
        cx.notify();
    }

    /// "Move".
    pub(crate) fn start_move(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        let Some((index, choice)) = ui.sheet.choice() else {
            return;
        };
        ui.sheet.begin();
        if let Some(mover) = &ui.mover {
            mover.run(index, choice);
        }
        cx.notify();
    }

    /// "Try again" and "Choose another computer": the sheet goes back to its first page.
    pub(crate) fn back_to_choosing(&mut self, cx: &mut Context<Self>) {
        if let Some(ui) = self.moving.as_mut() {
            ui.sheet.stage = Stage::Choosing;
            cx.notify();
        }
    }

    /// A button of the last page: Try again, Finish, Cancel the move, Release it here anyway.
    pub(crate) fn decide_move(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(ui) = self.moving.as_mut() else {
            return;
        };
        let Some((index, move_id, choice, decision)) = ui.sheet.deciding(action) else {
            return;
        };
        ui.sheet.begin();
        if let Some(mover) = &ui.mover {
            mover.finish(index, &move_id, choice, decision);
        }
        cx.notify();
    }

    /// The harness of a pane as the person knows it.
    fn harness_name(&self, pane: &Pane) -> String {
        let current = pane
            .agent
            .as_ref()
            .map_or("", |agent| agent.harness.as_str());
        soyeht_client::harness_picker::chip_title(
            self.state.harnesses(),
            current,
            None,
            Some(&pane.name),
        )
        .0
    }
}

/// A switch of the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toggle {
    SameRepository,
    StopTurn,
    /// "After the move": continue the work (true) or wait (false).
    Continue(bool),
}
