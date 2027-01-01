//! What a window holds of "Move to..." (contract 26, section 10.2): the computers it moves between, the
//! move it has open (the sheet, whether it is on screen, and the carrier behind it), the rules of
//! what a press on the sheet does, and the row of the pane's menu. The views only draw these and
//! forward the person's choices, so every rule here runs in a test without a window.

use super::{
    Action, Choice, Ended, Machine, Mover, Outcome, Pause, Sheet, Side, Stage, Update,
    alone::{Unreachable, offers, releases_in},
    machine::offers_session_move,
    menu::{self, Entry, Facts},
    words::fill,
};
use crate::{
    Connection, State, harness_picker,
    state::{MoveRecord, Unfinished},
    timestamp,
};
use soyeht_protocol::{
    MovePeer, MoveSide, Pane, PaneMode,
    client_policy::{
        MOVE_NO_COMPUTERS, MOVE_PAUSED_COMPUTER_GONE, MOVE_PAUSED_SOURCE_AWAY,
        MOVE_REFUSAL_ENGINE_TOO_OLD, MOVE_RELEASE_QUESTION, MOVE_THIS_COMPUTER, MOVE_TITLE,
        MOVE_UNREACHABLE,
    },
};
use std::sync::Arc;

/// One end of a move: how it says it is to the other end, and its engine.
#[derive(Clone)]
pub struct Computer {
    pub peer: MovePeer,
    /// What the words of a move call it in this window.
    pub name: String,
    /// What the window's list of machines calls it.
    pub listed: String,
    pub machine: Arc<dyn Machine + Send>,
}

impl Computer {
    pub fn side(&self) -> Side {
        Side {
            machine: Arc::clone(&self.machine),
            peer: self.peer.clone(),
        }
    }
}

/// The computers a session can move between (`machines::Set::computers`): the machine in view,
/// whose panes these are, and the other machines of the window, one that is away included.
#[derive(Clone, Default)]
pub struct Computers {
    pub source: Option<Computer>,
    pub others: Vec<Computer>,
}

impl Computers {
    /// Why no session of the source can move now, in the contract's words; none when at least one
    /// other computer is known to take one.
    fn obstacle(&self) -> Option<String> {
        let offers = |computer: &Computer| offers_session_move(computer.machine.as_ref());
        let said = |text, computer: &Computer| fill(text, &[("machine", &computer.name)]);
        let (Some(source), Some(first)) = (&self.source, self.others.first()) else {
            return Some(MOVE_NO_COMPUTERS.to_owned());
        };
        if offers(source) == Some(false) {
            return Some(said(MOVE_REFUSAL_ENGINE_TOO_OLD, source));
        }
        if self.others.iter().any(|other| offers(other) == Some(true)) {
            return None;
        }
        // One that has not answered may take a session once it does.
        let silent = self.others.iter().find(|other| offers(other).is_none());
        Some(silent.map_or_else(
            || said(MOVE_REFUSAL_ENGINE_TOO_OLD, first),
            |other| said(MOVE_UNREACHABLE, other),
        ))
    }

    /// Where the engine `engine_id` is among the others.
    fn position(&self, engine_id: &str) -> Option<usize> {
        self.others
            .iter()
            .position(|other| other.peer.engine_id == engine_id)
    }

    /// What the words of a move call the source: its name, once the window knows its computers.
    pub fn source_name(&self) -> &str {
        self.source
            .as_ref()
            .map_or(MOVE_THIS_COMPUTER, |source| &source.name)
    }

    /// The `(engine id, name)` the sheet lists the others by.
    fn names(&self) -> Vec<(String, String)> {
        self.others
            .iter()
            .map(|other| (other.peer.engine_id.clone(), other.name.clone()))
            .collect()
    }

    /// Where the computer the session went to is among the others: "Bring it back" asks it to
    /// cancel, so the record offers it only when it is a machine of this window.
    pub fn reaches(&self, record: &MoveRecord) -> Option<usize> {
        self.position(&record.peer.engine_id)
    }

    /// These computers and `peer`, the other end of a move that is no machine of the window and that
    /// nobody can ask, with its place among the others.
    fn with_unreachable(&self, peer: &MovePeer) -> (Self, usize) {
        let mut computers = self.clone();
        computers.others.push(Computer {
            peer: peer.clone(),
            name: peer.name.clone(),
            listed: peer.name.clone(),
            machine: Arc::new(Unreachable),
        });
        (computers, self.others.len())
    }

    /// Where the other end of an unfinished move is among the others, when this window can finish
    /// it: the carrier starts from the source's end of a move, so the machine in view must be its
    /// source and the computer it went to a machine of this window. What the banner offers
    /// ([`offers`](super::offers)) and the sheet it opens depend on it.
    pub fn holds_other_end(&self, open: &Unfinished) -> Option<usize> {
        let peer = open
            .peer
            .as_ref()
            .filter(|_| open.side == MoveSide::Source)?;
        self.position(&peer.engine_id)
    }

    /// Whether a move that starts on the source, as its engine last told `state`, waits and could
    /// be finished or cancelled from this window while the source answers.
    pub fn hold_an_open_move(&self, state: &State) -> bool {
        let open = state.unfinished_moves(&[], self.source_name());
        open.iter().any(|open| {
            let reaches = self.holds_other_end(open).is_some();
            !offers(&open.side, &open.state, reaches, true).is_empty()
        })
    }
}

/// What the person presses on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// The chip of the pane shows the sheet again.
    Reopen,
    Close,
    Cancel,
    Computer(usize),
    Project(usize),
    /// "Clone it there", in place of a project of the computer.
    CloneIt,
    /// "Push the branch", when the work is over the limits.
    Push,
    /// A computer that did not answer is asked again.
    CheckAgain,
    SameRepository,
    StopTurn,
    /// "After the move": continue the work (true) or wait (false).
    Continue(bool),
    Start,
    /// "Try again": the first page, with every computer asked afresh.
    Back,
    /// "Stop the turn and move", on the page of a refusal because the turn runs.
    StopAndMove,
    /// A button of the last page: Finish, Cancel the move, Release it here anyway.
    Decide(Action),
}

/// An open move of the window: the sheet that shows it and the carrier that runs it.
pub struct Held {
    pub sheet: Sheet,
    /// The sheet is on screen. A move whose sheet the person closed goes on, with its chip on the
    /// pane's header, until it ends.
    pub shown: bool,
    /// What the sheet calls the pane.
    pub pane_name: String,
    /// The computers of the sheet its carrier has no way to: one the person removed, one for which
    /// they accepted another engine, and one that was no machine of the window when it opened.
    gone: Vec<usize>,
    /// The person is asked whether to release the session with nobody to say that it does not run
    /// on the other computer.
    asks_release: bool,
    /// The source refused the release because its lease runs.
    too_soon: bool,
    /// `None` in a replay, which has no engine to move between.
    mover: Option<Mover>,
}

/// Holds `made` in the window's slot, unless a move is already open there: one move at a time, and
/// a request for another shows the sheet of the one that is open (a banner pressed while a move
/// runs hidden must not replace it, which would drop its carrier while the engines go on).
/// `made` runs only when the slot is free. `true` when a move began.
pub fn begin(slot: &mut Option<Held>, made: impl FnOnce() -> Option<Held>) -> bool {
    if let Some(open) = slot {
        open.shown = true;
        return false;
    }
    *slot = made();
    slot.is_some()
}

impl Held {
    /// A sheet that only shows `sheet`, for a replay.
    pub fn shown(sheet: Sheet, pane_name: &str) -> Self {
        Self {
            sheet,
            shown: true,
            pane_name: pane_name.to_owned(),
            gone: Vec::new(),
            asks_release: false,
            too_soon: false,
            mover: None,
        }
    }

    /// "Move to...": the sheet over every computer the session could move to, each of which is
    /// asked whether it can take it. `deliver` hands the carrier's updates to the window.
    pub fn open(
        state: &State,
        computers: &Computers,
        pane_id: &str,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let pane = state.pane(pane_id)?;
        // The last other machine may have been removed under a sheet that asks to try again.
        computers.others.first()?;
        let sheet = Sheet::new(
            pane_id,
            computers.source_name(),
            &harness_name(state, pane),
            &computers.names(),
        );
        let mover = Self::mover(computers, deliver)?;
        mover.check(pane_id);
        Some(Self::with(sheet, &pane.name, mover))
    }

    /// The banner of a move that did not finish asked to finish it or to cancel it: the sheet
    /// opens on the move, over the computer that holds its other end, and does what was asked.
    pub fn over_unfinished(
        state: &State,
        computers: &Computers,
        (move_id, decision): (&str, Action),
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let open = state
            .unfinished_moves(&[], computers.source_name())
            .into_iter()
            .find(|open| open.move_id == move_id)?;
        let pane = state.pane(open.pane_id.as_deref()?)?;
        let decision = (move_id, decision);
        if let Some(index) = computers.holds_other_end(&open) {
            return Self::over_move(state, computers, (pane, index), decision, deliver);
        }
        if !offers(&open.side, &open.state, false, true).contains(&decision.1) {
            return None;
        }
        let (computers, index) = computers.with_unreachable(open.peer.as_ref()?);
        let mut held = Self::over(state, &computers, (pane, index), move_id, deliver)?;
        held.gone.push(index);
        held.press(Act::Decide(decision.1));
        Some(held)
    }

    /// "Bring it back" on the record of a pane whose session moved: the sheet opens on the move,
    /// over the computer the session went to, and cancels it, which asks that computer to cancel
    /// and releases this computer's copy after its own answer (section 8.3). The same carrier
    /// steps as the banner's "Cancel the move".
    pub fn bringing_back(
        state: &State,
        computers: &Computers,
        pane_id: &str,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let record = state.move_record(pane_id)?;
        let index = computers.reaches(&record)?;
        let pane = state.pane(pane_id)?;
        let mut held = Self::over(state, computers, (pane, index), &record.move_id, deliver)?;
        if let Some(mover) = &held.mover {
            mover.note_committed(index, &record.move_id);
        }
        held.press(Act::Decide(Action::CancelMove));
        Some(held)
    }

    /// "Release it here anyway" on the record of a pane whose session went to a computer that is no
    /// machine of the window: the sheet opens on the move and asks first, and nothing is sent.
    pub fn releasing(
        state: &State,
        computers: &Computers,
        pane_id: &str,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let (pane, record) = (state.pane(pane_id)?, state.move_record(pane_id)?);
        if computers.reaches(&record).is_some() {
            return None;
        }
        let (computers, index) = computers.with_unreachable(&record.peer);
        let place = (pane, index);
        let mut held = Self::over(state, &computers, place, &record.move_id, deliver)?;
        held.gone.push(index);
        held.sheet.stage = Stage::Ended(Ended::Paused {
            move_id: Some(record.move_id),
            lines: Vec::new(),
            actions: vec![Action::Force],
        });
        held.asks_release = true;
        Some(held)
    }

    /// The sheet over the move `move_id` of `pane`, which is open on the computer at `index`, and
    /// does what `decision` says.
    fn over_move(
        state: &State,
        computers: &Computers,
        place: (&Pane, usize),
        (move_id, decision): (&str, Action),
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let mut held = Self::over(state, computers, place, move_id, deliver)?;
        held.press(Act::Decide(decision));
        Some(held)
    }

    /// The sheet over the move `move_id` of `pane`, which is open on the computer at `index`.
    fn over(
        state: &State,
        computers: &Computers,
        (pane, index): (&Pane, usize),
        move_id: &str,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Self> {
        let sheet = Sheet::over_open_move(
            &pane.pane_id,
            computers.source_name(),
            &harness_name(state, pane),
            &computers.names(),
            index,
            move_id,
        )
        .with_choice(state.move_choice(move_id));
        let mover = Self::mover(computers, deliver)?;
        Some(Self::with(sheet, &pane.name, mover))
    }

    fn mover(
        computers: &Computers,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Option<Mover> {
        let source = computers.source.as_ref()?.side();
        let others = computers.others.iter().map(Computer::side).collect();
        Some(Mover::open(source, others, deliver))
    }

    fn with(sheet: Sheet, pane_name: &str, mover: Mover) -> Self {
        Self {
            mover: Some(mover),
            ..Self::shown(sheet, pane_name)
        }
    }

    /// The move this window carries, for the banner not to call it unfinished.
    pub fn move_id(&self) -> Option<&str> {
        self.sheet.move_id.as_deref()
    }

    /// Whether this is the open move of `pane_id`.
    pub fn is_of(&self, pane_id: &str) -> bool {
        self.sheet.pane_id == pane_id
    }

    /// Whether the move waits for the person, who has to read its sheet to decide.
    pub fn is_paused(&self) -> bool {
        matches!(self.sheet.stage, Stage::Ended(Ended::Paused { .. }))
    }

    /// The move and its choices to remember when a paused sheet closes, so Finish from the banner
    /// keeps them.
    pub fn paused_choice(&self) -> Option<(String, Choice)> {
        self.is_paused()
            .then(|| Some((self.move_id()?.to_owned(), self.sheet.active_choice()?)))
            .flatten()
    }

    /// Whether the move has begun and is not over: its carrier runs, or it waits for the person.
    pub fn has_begun(&self) -> bool {
        self.is_paused() || matches!(self.sheet.stage, Stage::Moving { .. })
    }

    /// The question the sheet shows in place of its page, before a release that nobody but the source
    /// is asked about: the window cannot know whether the other computer runs the session. Any answer
    /// but [`Action::Force`] closes the sheet and leaves the move as it is.
    pub fn release_question(&self, computers: &Computers) -> Option<String> {
        let other = self.sheet.candidate().filter(|_| self.asks_release)?;
        Some(said(MOVE_RELEASE_QUESTION, &other.name, computers))
    }

    /// What a paused sheet says: its pause, when a source whose lease runs lets go of the session, and
    /// what stays open and where when the source does not answer or the other end left the window (contract
    /// 26, section 10.2).
    pub fn paused_lines(&self, state: &State, computers: &Computers) -> Vec<String> {
        let (Stage::Ended(Ended::Paused { lines, .. }), Some(other)) =
            (&self.sheet.stage, self.sheet.candidate())
        else {
            return Vec::new();
        };
        let committed = state.move_committed_at(&self.sheet.pane_id);
        let source = computers.source_name();
        let mut lines = if self.too_soon && self.end_gone() {
            vec![releases_in(committed, timestamp::now(), source)]
        } else {
            lines.clone()
        };
        if state.connection != Connection::Connected {
            lines.push(said(MOVE_PAUSED_SOURCE_AWAY, &other.name, computers));
        } else if computers.position(&other.engine_id).is_none() {
            lines.push(said(MOVE_PAUSED_COMPUTER_GONE, &other.name, computers));
        }
        lines
    }

    /// What the chip of the pane says while the sheet is hidden and the engine has told no phase of
    /// the move (its source went silent before it did): without it nothing would show the sheet again.
    pub fn chip(&self, pane_id: &str) -> Option<String> {
        (!self.shown && self.is_of(pane_id)).then(|| {
            let line = self.sheet.progress();
            line.unwrap_or_else(|| MOVE_TITLE.to_owned())
        })
    }

    /// The person accepted another engine on the computer that had `engine_id`, or removed it. A
    /// sheet that lists it and has begun nothing is over with (`true`: the window forgets it). A
    /// move with that computer as its other end is cancelled, and its sheet says how that ended; a
    /// move with another goes on.
    pub fn engine_changed(&mut self, engine_id: &str) -> bool {
        let listed = &self.sheet.candidates;
        let Some(index) = listed.iter().position(|c| c.engine_id == engine_id) else {
            return false;
        };
        if !self.has_begun() {
            return true;
        }
        // The other end is asked once more, while a removed one may still answer.
        if self.sheet.chosen == Some(index) {
            // A carrier that has not named the move yet has only its run to cancel.
            match self.sheet.move_id {
                Some(_) => _ = self.press(Act::Decide(Action::CancelMove)),
                None => self.abandon(),
            }
        }
        self.gone.push(index);
        false
    }

    /// Whether the carrier has no way to the other end of the move.
    fn end_gone(&self) -> bool {
        let chosen = self.sheet.chosen;
        chosen.is_some_and(|index| self.gone.contains(&index))
    }

    /// Cancels what the carrier does, for a window that is about to forget the move.
    pub fn abandon(&self) {
        if let Some(mover) = &self.mover {
            mover.cancel();
        }
    }

    /// What a press on the sheet does to it. `true` when the move is over with, and the window
    /// forgets it. A paused sheet always closes: that cancels nothing on either end, and the sheet
    /// says where the move stays ([`Self::paused_lines`]). A release that nobody but the source is
    /// asked about is done at a second press, after [`Self::release_question`].
    pub fn press(&mut self, act: Act) -> bool {
        let end_gone = self.end_gone();
        let sheet = &mut self.sheet;
        match act {
            // Its carrier would ask, or move to, an engine it names wrongly: the window opens the
            // sheet again, over the engines as they are now.
            Act::Back if !self.gone.is_empty() => return true,
            Act::StopAndMove if end_gone => return true,
            Act::Reopen => self.shown = true,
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
            Act::CloneIt => sheet.choose_clone(),
            Act::Push => {
                // A sheet with no mover (a replay) has nothing to push with: it stays as it was.
                if let Some(mover) = &self.mover
                    && sheet.begin_push()
                {
                    mover.push(&sheet.pane_id);
                }
            }
            Act::CheckAgain => {
                let recheck: Vec<usize> = sheet
                    .candidates
                    .iter()
                    .enumerate()
                    .filter_map(|(index, candidate)| {
                        matches!(
                            candidate.readiness,
                            super::Readiness::Failed | super::Readiness::Refused(_)
                        )
                        .then_some(index)
                    })
                    .collect();
                sheet.check_again();
                if !recheck.is_empty()
                    && let Some(mover) = &self.mover
                {
                    mover.check_targets(&sheet.pane_id, recheck);
                }
            }
            Act::SameRepository => sheet.confirm_same_repository = !sheet.confirm_same_repository,
            Act::StopTurn => sheet.stop_turn = !sheet.stop_turn,
            Act::Continue(continue_work) => sheet.continue_work = continue_work,
            Act::Start => {
                if let Some((index, choice)) = sheet.choice() {
                    self.run(index, choice);
                }
            }
            Act::StopAndMove => {
                if let Some((index, choice)) = sheet.stop_and_move() {
                    self.run(index, choice);
                }
            }
            Act::Back => {
                self.too_soon = false;
                sheet.try_again();
                self.check();
            }
            Act::Decide(Action::Force) if end_gone && !self.asks_release => {
                self.asks_release = true;
            }
            Act::Decide(action) => {
                self.asks_release = false;
                self.too_soon = false;
                if let Some((index, move_id, choice, decision)) = sheet.deciding(action) {
                    let decision = if end_gone { decision.alone() } else { decision };
                    sheet.begin();
                    if let Some(mover) = &self.mover {
                        mover.finish(index, &move_id, choice, decision);
                    }
                }
            }
        }
        false
    }

    fn check(&self) {
        if let Some(mover) = &self.mover {
            mover.check(&self.sheet.pane_id);
        }
    }

    fn run(&mut self, index: usize, choice: Choice) {
        self.too_soon = false;
        self.sheet.begin();
        if let Some(mover) = &self.mover {
            mover.run(index, choice);
        }
    }

    /// What the carrier tells. A move whose sheet is closed that ends otherwise than moved opens
    /// it again: the person has to read what happened. `true` when the move is over with and the
    /// window forgets it (one that moved, behind a closed sheet).
    pub fn told(&mut self, update: Update) -> bool {
        let pushed = matches!(update, Update::Pushed(Ok(_)));
        let pause = match &update {
            Update::Ended {
                outcome: Outcome::Paused(pause),
                ..
            } => Some(pause.clone()),
            _ => None,
        };
        if matches!(update, Update::Ended { .. }) {
            self.too_soon = pause == Some(Pause::TooSoon);
        }
        self.sheet.apply(update);
        // The branch is on its origin: every computer is asked afresh, for the bundle is smaller.
        if pushed && self.sheet.stage == Stage::Choosing {
            self.check();
        }
        let end_gone = self.end_gone();
        let Stage::Ended(ended) = &mut self.sheet.stage else {
            return false;
        };
        // With nobody to ask at the other end the move cannot be finished: what did not commit is
        // cancelled on the source, and what did is released by force.
        if let (Ended::Paused { lines, actions, .. }, Some(pause), true) = (ended, pause, end_gone)
        {
            let committed = matches!(
                pause,
                Pause::Nowhere | Pause::TooSoon | Pause::CancellingHere { committed: true }
            );
            *actions = vec![if committed {
                Action::Force
            } else {
                Action::CancelMove
            }];
            // The window cannot know that the other computer did not start the session.
            if pause == Pause::Nowhere {
                lines.clear();
            }
        }
        let gone = !self.shown && matches!(self.sheet.stage, Stage::Ended(Ended::Moved(_)));
        self.shown = self.shown || !gone;
        gone
    }
}

/// What the header chip of `pane_id` says while its move runs: the carrier's own phase and byte
/// count first (contract 26, section 9.3), else what the engine told, else the hidden sheet's
/// fallback before any phase is told.
pub fn chip_text(state: &State, open: Option<&Held>, pane_id: &str) -> Option<String> {
    open.and_then(|held| held.is_of(pane_id).then(|| held.sheet.progress()).flatten())
        .or_else(|| state.move_chip(pane_id))
        .or_else(|| open?.chip(pane_id))
}

/// The row "Move to..." of a pane's menu: whether it works, and why not. A terminal shows it too,
/// dimmed with the reason.
pub fn pane_entry(state: &State, computers: &Computers, open: Option<&Held>, pane: &Pane) -> Entry {
    let record = state.move_record(&pane.pane_id);
    let obstacle = computers.obstacle();
    menu::entry(Facts {
        agent: pane.mode == PaneMode::Agent,
        moved_to: record.as_ref().map(|record| record.peer.name.as_str()),
        moving: open.is_some_and(|held| held.is_of(&pane.pane_id)) || state.moving(&pane.pane_id),
        obstacle: obstacle.as_deref(),
        connected: state.connection == Connection::Connected,
    })
}

/// A sentence of a move with its computers filled in: the other end, `machine`, and the source.
fn said(text: &str, machine: &str, computers: &Computers) -> String {
    let source = computers.source_name();
    fill(text, &[("machine", machine), ("source", source)])
}

/// The harness of a pane as the person knows it.
fn harness_name(state: &State, pane: &Pane) -> String {
    let current = pane
        .agent
        .as_ref()
        .map(|agent| agent.harness.as_str())
        .unwrap_or_default();
    harness_picker::chip_title(state.harnesses(), current, None, Some(&pane.name)).0
}

#[cfg(test)]
mod tests;
