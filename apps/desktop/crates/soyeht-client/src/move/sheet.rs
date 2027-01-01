//! What the sheet of "Move to..." shows and what the person has chosen on it (contract 26,
//! section 10.2), as a value that applies what the [`Mover`](super::Mover) tells it. The views
//! only draw it and forward the person's choices, so every rule here runs in a test without a
//! window.

use super::{
    carrier::{Checked, Choice, End},
    mover::Update,
    outcome::{Arrival, Cause, Outcome, Pause, Refused, Report},
    start::Decision,
    words::{self, Names},
};
use soyeht_protocol::{
    ErrorKind, MoveFinding, MovePhase, MovePushResult, MoveRefusal, MoveWorkspace, ProjectTrust,
    client_policy::{
        MOVE_CANCELLED, MOVE_FORCED, MOVE_NOTHING_LOST, MOVE_PAUSED_CANCELLING,
        MOVE_PAUSED_CANCELLING_HERE, MOVE_PAUSED_CANNOT_FINISH, MOVE_PAUSED_COMMITTING,
        MOVE_PAUSED_COPYING, MOVE_PAUSED_NOWHERE, MOVE_PUSH_BUSY, MOVE_REFUSAL_FOLDER_NOT_TRUSTED,
        MOVE_REFUSAL_LEASE_RUNNING, MOVE_REFUSAL_OTHER, MOVE_REFUSAL_PUSH_FAILED,
        MOVE_TRUST_NOTICE, MOVE_WAITING_SOURCE, MOVE_WAITING_TARGET,
    },
};

/// What `move.check` and `move.target.check` said of one computer the session could move to.
#[derive(Debug, Clone, PartialEq)]
pub enum Readiness {
    Checking,
    Ready(Box<Checked>),
    /// Why not, in words, with the one that says what to do first.
    Refused(Vec<String>),
    /// The computer was not asked, or did not answer: it can be asked again.
    Failed,
}

/// A computer the session could move to.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub engine_id: String,
    pub name: String,
    pub readiness: Readiness,
    /// The session's work is over the limits, which pushing the branch can lift (section 8.4).
    pub too_large: bool,
}

/// A project of the chosen computer: a workspace there that has this repository, or one that has
/// another origin and which the person may say is the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub workspace: MoveWorkspace,
    pub other_origin: bool,
}

/// What a person can do about a move that did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// "Try again" and "Finish".
    Finish,
    /// "Cancel the move": before the commit, or bringing it back after it.
    CancelMove,
    /// "Release it here anyway": the target cannot be asked.
    Force,
}

impl Action {
    /// The decision of the carrier this action is.
    pub fn decision(self) -> Decision {
        match self {
            Self::Finish => Decision::Finish,
            Self::CancelMove => Decision::Cancel,
            Self::Force => Decision::Force,
        }
    }
}

/// How the move ended, for the sheet's last page.
#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    Moved(Box<Arrival>),
    /// An engine refused before anything left the computer. `turn_running` says the one refusal
    /// the sheet can lift is among them: the agent's turn runs, and "Stop the turn and move" is
    /// the person's way on.
    Refused {
        lines: Vec<String>,
        turn_running: bool,
        /// The work is over the limits: "Push the branch" is the person's way on (section 8.4).
        too_large: bool,
    },
    /// The session is where it was; `lines` say what happened.
    Stopped {
        lines: Vec<String>,
        try_again: bool,
    },
    /// The person decides: what happened, and what they can do. `move_id` is the move the actions
    /// name (`Mover::finish`); it is not known only for a pause the sheet did not see begin.
    Paused {
        move_id: Option<String>,
        lines: Vec<String>,
        actions: Vec<Action>,
    },
}

/// What a running move waits for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Notice {
    /// An engine does not answer; the carrier keeps asking.
    Silent(End),
    /// An engine is finishing what the carrier asked of it (a source that is still committing).
    Waiting(End),
}

/// What the sheet is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Choosing,
    /// "Push the branch" runs on the source: a visible step of its own, and not a move.
    Pushing,
    Moving {
        phase: Option<MovePhase>,
        /// Bytes sent of the bytes to send.
        sent: Option<(u64, u64)>,
        /// What the person is told while an engine does not answer or is finishing.
        notice: Option<Notice>,
    },
    Ended(Ended),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub pane_id: String,
    /// What the words of the move call the source, whose pane this is.
    pub source: String,
    /// The agent's harness as the person knows it, for the refusals that name it.
    pub harness: String,
    pub candidates: Vec<Candidate>,
    pub chosen: Option<usize>,
    pub project: Option<usize>,
    /// "Clone it there" is chosen in place of a project of the computer (section 5.6).
    pub clone_it: bool,
    /// The branch was pushed during this sheet: pushing it again would not make the move smaller.
    pub pushed: bool,
    pub confirm_same_repository: bool,
    pub stop_turn: bool,
    pub continue_work: bool,
    /// The move the last run began, as the carrier reported it.
    pub move_id: Option<String>,
    /// The choices remembered from a paused sheet that closed before reopening from the banner.
    resumed_choice: Option<Choice>,
    pub stage: Stage,
}

impl Sheet {
    /// A sheet over the computers `(engine id, name)` the person could move `pane_id` to, from the
    /// one called `source`.
    pub fn new(pane_id: &str, source: &str, harness: &str, computers: &[(String, String)]) -> Self {
        Self {
            pane_id: pane_id.to_owned(),
            source: source.to_owned(),
            harness: harness.to_owned(),
            candidates: computers
                .iter()
                .map(|(engine_id, name)| Candidate {
                    engine_id: engine_id.clone(),
                    name: name.clone(),
                    readiness: Readiness::Checking,
                    too_large: false,
                })
                .collect(),
            chosen: None,
            project: None,
            clone_it: false,
            pushed: false,
            confirm_same_repository: false,
            stop_turn: false,
            move_id: None,
            resumed_choice: None,
            continue_work: false,
            stage: Stage::Choosing,
        }
    }

    /// The sheet over a move that is open (the banner of section 10.5 finishes it): it is already
    /// on the computer that holds the other end, and shows the progress of the call that follows.
    pub fn over_open_move(
        pane_id: &str,
        source: &str,
        harness: &str,
        computers: &[(String, String)],
        chosen: usize,
        move_id: &str,
    ) -> Self {
        let mut sheet = Self::new(pane_id, source, harness, computers);
        sheet.chosen = Some(chosen).filter(|index| *index < sheet.candidates.len());
        sheet.move_id = Some(move_id.to_owned());
        sheet.begin();
        sheet
    }

    /// Attaches the choices remembered from a closed paused sheet.
    pub fn with_choice(mut self, choice: Option<Choice>) -> Self {
        self.resumed_choice = choice;
        self
    }

    pub fn candidate(&self) -> Option<&Candidate> {
        self.chosen.and_then(|index| self.candidates.get(index))
    }

    /// What the chosen computer found, when it is ready.
    pub fn checked(&self) -> Option<&Checked> {
        match &self.candidate()?.readiness {
            Readiness::Ready(checked) => Some(checked),
            _ => None,
        }
    }

    /// The projects of the chosen computer: those with this repository first, then the others.
    pub fn projects(&self) -> Vec<Project> {
        let Some(checked) = self.checked() else {
            return Vec::new();
        };
        let found = |list: &[MoveWorkspace], other_origin| {
            list.iter()
                .map(|workspace| Project {
                    workspace: workspace.clone(),
                    other_origin,
                })
                .collect::<Vec<_>>()
        };
        let mut projects = found(&checked.target.workspaces, false);
        projects.extend(found(&checked.target.other_origins, true));
        projects
    }

    /// Chooses a computer; its first trusted project is the choice until the person picks another.
    pub fn choose(&mut self, index: usize) {
        if index >= self.candidates.len() || self.stage != Stage::Choosing {
            return;
        }
        self.chosen = Some(index);
        self.confirm_same_repository = false;
        self.project = self
            .projects()
            .iter()
            .position(|project| project.workspace.trust == ProjectTrust::Trusted);
        // No project of the repository there, and the computer can clone it: that is the choice.
        self.clone_it = self.project.is_none() && self.can_clone();
        if let Some(checked) = self.checked() {
            self.continue_work = checked.summary.turn_running;
        }
    }

    pub fn choose_project(&mut self, index: usize) {
        if index < self.projects().len() && self.stage == Stage::Choosing {
            self.project = Some(index);
            self.clone_it = false;
            self.confirm_same_repository = false;
        }
    }

    /// The chosen computer has no project of the repository open and can clone it.
    pub fn can_clone(&self) -> bool {
        self.checked().is_some_and(|checked| {
            checked.target.cloneable == Some(true) && checked.target.workspaces.is_empty()
        })
    }

    /// "Clone it there", in place of a project of the computer.
    pub fn choose_clone(&mut self) {
        if self.can_clone() && self.stage == Stage::Choosing {
            self.clone_it = true;
            self.project = None;
            self.confirm_same_repository = false;
        }
    }

    /// "Push the branch" is offered: a computer was refused because the work is over the limits,
    /// and the branch has not been pushed since.
    pub fn can_push(&self) -> bool {
        self.stage == Stage::Choosing
            && !self.pushed
            && self.candidates.iter().any(|candidate| candidate.too_large)
    }

    /// The person pressed "Push the branch": the sheet shows the step until the source answers.
    pub fn begin_push(&mut self) -> bool {
        let pushable = self.can_push()
            || matches!(
                self.stage,
                Stage::Ended(Ended::Refused {
                    too_large: true,
                    ..
                })
            ) && !self.pushed;
        if pushable {
            self.stage = Stage::Pushing;
        }
        pushable
    }

    fn selected_project(&self) -> Option<Project> {
        self.projects().into_iter().nth(self.project?)
    }

    fn selected_trusted(&self) -> bool {
        self.clone_it
            || self
                .selected_project()
                .is_some_and(|project| project.workspace.trust == ProjectTrust::Trusted)
    }

    /// The chosen project is of another origin, so the person must say it is the same one.
    pub fn needs_confirmation(&self) -> bool {
        self.selected_project()
            .is_some_and(|project| project.other_origin)
    }

    /// The agent's turn runs, so the move stops it first and the sheet says so.
    pub fn turn_running(&self) -> bool {
        self.checked()
            .is_some_and(|checked| checked.summary.turn_running)
    }

    /// What the sheet says before "Move": the copy is trusted on the computer like the folder it
    /// comes from (contract 26, section 7.1), or that the chosen folder is not trusted yet.
    /// `trustWorktree` is sent only when the chosen folder is trusted or cloned.
    pub fn trust_notice(&self) -> Option<String> {
        let text = if self.clone_it {
            MOVE_TRUST_NOTICE
        } else {
            let project = self.selected_project()?;
            if project.workspace.trust == ProjectTrust::Trusted {
                MOVE_TRUST_NOTICE
            } else {
                MOVE_REFUSAL_FOLDER_NOT_TRUSTED
            }
        };
        Some(words::fill(text, &[("machine", self.names_of_chosen())]))
    }

    /// Whether "Move" does something.
    pub fn can_move(&self) -> bool {
        self.stage == Stage::Choosing
            && self.selected_trusted()
            && (!self.needs_confirmation() || self.confirm_same_repository)
            && (!self.turn_running() || self.stop_turn)
    }

    /// What the person chose, for the carrier; none until "Move" does something.
    pub fn choice(&self) -> Option<(usize, Choice)> {
        self.can_move().then(|| self.made()).flatten()
    }

    /// The choices for the current move, whether made on this sheet or carried from a closed one.
    pub fn active_choice(&self) -> Option<Choice> {
        self.made()
            .map(|(_, choice)| choice)
            .or_else(|| self.resumed_choice.clone())
    }

    /// What the person chose for a move that has begun, with the move and the decision of a button
    /// of its last page (Try again, Finish, Cancel the move, Release it here anyway). A sheet that
    /// is not over the move it finishes (the banner of section 10.5) has no project chosen: the
    /// carrier takes the states of the engines and asks the project of nobody.
    pub fn deciding(&self, action: Action) -> Option<(usize, String, Choice, Decision)> {
        let index = self.chosen?;
        let choice = self.active_choice().unwrap_or_else(|| Choice {
            pane_id: self.pane_id.clone(),
            ..Choice::default()
        });
        Some((index, self.move_id.clone()?, choice, action.decision()))
    }

    fn made(&self) -> Option<(usize, Choice)> {
        let workspace_id = if self.clone_it {
            String::new()
        } else {
            self.projects()
                .into_iter()
                .nth(self.project?)?
                .workspace
                .workspace_id
        };
        Some((
            self.chosen?,
            Choice {
                pane_id: self.pane_id.clone(),
                workspace_id,
                clone_project: self.clone_it,
                confirm_same_repository: self.confirm_same_repository,
                // The sheet says it (`trust_notice`) wherever a move can begin, so the answer is
                // the person's when they press "Move" (contract 26, section 7.1).
                trust_worktree: self.selected_trusted(),
                stop_turn: self.stop_turn,
                continue_work: self.continue_work,
            },
        ))
    }

    /// "Check again": every computer that is not ready (failed or refused) is asked again, and
    /// ready ones keep what they said.
    pub fn check_again(&mut self) {
        for candidate in &mut self.candidates {
            if matches!(
                candidate.readiness,
                Readiness::Failed | Readiness::Refused(_)
            ) {
                candidate.readiness = Readiness::Checking;
                candidate.too_large = false;
            }
        }
    }

    /// "Try again" after an end that left the session where it was: the first page again, over
    /// the same computers, which are asked afresh (what they said is not what they say now). What
    /// the person chose about the turn and the work after the move stays.
    pub fn try_again(&mut self) {
        for candidate in &mut self.candidates {
            candidate.readiness = Readiness::Checking;
            candidate.too_large = false;
        }
        self.chosen = None;
        self.project = None;
        self.clone_it = false;
        self.confirm_same_repository = false;
        self.move_id = None;
        self.resumed_choice = None;
        self.stage = Stage::Choosing;
    }

    /// "Stop the turn and move" on the page of a refusal because the turn runs: the sheet is the
    /// first page again with the switch on, and the choice it makes is what "Move" would run.
    pub fn stop_and_move(&mut self) -> Option<(usize, Choice)> {
        let Stage::Ended(Ended::Refused {
            turn_running: true, ..
        }) = &self.stage
        else {
            return None;
        };
        self.stage = Stage::Choosing;
        self.stop_turn = true;
        self.choice()
    }

    /// The sheet's page changes to the progress: the person pressed "Move".
    pub fn begin(&mut self) {
        self.stage = Stage::Moving {
            phase: None,
            sent: None,
            notice: None,
        };
    }

    fn names(&self, index: usize) -> Names<'_> {
        Names {
            machine: self
                .candidates
                .get(index)
                .map_or("", |candidate| candidate.name.as_str()),
            source: &self.source,
            harness: &self.harness,
        }
    }

    fn lines(&self, index: usize, findings: &[MoveFinding]) -> Vec<String> {
        findings
            .iter()
            .map(|finding| words::refusal(finding, self.names(index)))
            .collect()
    }

    /// Takes what the carrier says.
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Checked { index, answer } => self.checked_answer(index, answer),
            Update::Report { index, report } => {
                if Some(index) == self.chosen {
                    if let Report::Move(move_id) = &report {
                        self.move_id = Some(move_id.clone());
                    }
                    self.reported(report);
                }
            }
            Update::Ended { index, outcome } => {
                let ended = self.ended(index, outcome);
                self.stage = Stage::Ended(ended);
            }
            Update::Pushed(answer) => self.pushed_answer(answer),
        }
    }

    /// The source answered "Push the branch": the first page again, over computers that are asked
    /// afresh (the bundle is smaller now), or why it did not work.
    fn pushed_answer(&mut self, answer: Result<MovePushResult, Box<Outcome>>) {
        if self.stage != Stage::Pushing {
            return;
        }
        match answer {
            Ok(_) => {
                self.try_again();
                self.pushed = true;
            }
            Err(outcome) => {
                let lines = match *outcome {
                    Outcome::Refused(Refused { findings, .. }) => self.lines(0, &findings),
                    // A push of this pane is still running (the one whose answer the client did
                    // not wait for): it is not a failure, and asking again soon is the way on.
                    Outcome::Stopped {
                        cause: Cause::Failed(kind),
                        ..
                    } if is_busy(&kind) => vec![MOVE_PUSH_BUSY.to_owned()],
                    _ => vec![words::fill(
                        MOVE_REFUSAL_PUSH_FAILED,
                        &[("source", &self.source)],
                    )],
                };
                self.stage = Stage::Ended(Ended::Stopped {
                    lines,
                    try_again: true,
                });
            }
        }
    }

    fn checked_answer(&mut self, index: usize, answer: Result<Box<Checked>, Box<Outcome>>) {
        let mut too_large = false;
        let readiness = match answer {
            Ok(checked) => Readiness::Ready(checked),
            Err(outcome) => match *outcome {
                Outcome::Refused(Refused { findings, .. }) => {
                    too_large = findings
                        .iter()
                        .any(|finding| finding.reason == MoveRefusal::TooLarge);
                    Readiness::Refused(self.lines(index, &findings))
                }
                _ => Readiness::Failed,
            },
        };
        let Some(candidate) = self.candidates.get_mut(index) else {
            return;
        };
        candidate.readiness = readiness;
        candidate.too_large = too_large;
        self.preselect();
    }

    /// Until the person picks a computer, the choice is the first of the list that is ready, once
    /// every one before it has answered: never the one that answers first, and it does not move
    /// from one computer to another under the person's hand (the `preselected` section of
    /// `contracts/vectors/move.json`).
    fn preselect(&mut self) {
        let mut answered = self
            .candidates
            .iter()
            .take_while(|candidate| candidate.readiness != Readiness::Checking);
        let first = answered.position(|c| matches!(c.readiness, Readiness::Ready(_)));
        if let Some(index) = first.filter(|_| self.chosen.is_none()) {
            self.choose(index);
        }
    }

    fn reported(&mut self, report: Report) {
        let Stage::Moving {
            phase,
            sent,
            notice,
        } = &mut self.stage
        else {
            return;
        };
        match report {
            Report::Move(_) => {}
            Report::Phase(next) => {
                *phase = Some(next);
                *notice = None;
            }
            Report::Sent { done, total } => *sent = Some((done, total)),
            Report::Unreachable(end) => *notice = Some(Notice::Silent(end)),
            Report::Waiting(end) => *notice = Some(Notice::Waiting(end)),
            Report::Reached(_) => *notice = None,
        }
    }

    fn ended(&self, index: usize, outcome: Outcome) -> Ended {
        let names = self.names(index);
        match outcome {
            Outcome::Moved(arrival) => Ended::Moved(arrival),
            Outcome::Refused(refused) => Ended::Refused {
                turn_running: refused
                    .findings
                    .iter()
                    .any(|finding| finding.reason == MoveRefusal::TurnRunning),
                too_large: refused
                    .findings
                    .iter()
                    .any(|finding| finding.reason == MoveRefusal::TooLarge),
                lines: self.lines(index, &refused.findings),
            },
            Outcome::Stopped { cause, try_again } => Ended::Stopped {
                lines: stopped_lines(&cause, names),
                try_again,
            },
            Outcome::Paused(pause) => paused(&pause, names, self.move_id.clone()),
        }
    }

    /// The words that say which computer does not answer, while one does not.
    pub fn silent(&self) -> Option<String> {
        let Stage::Moving {
            phase,
            notice: Some(Notice::Silent(end)),
            ..
        } = &self.stage
        else {
            return None;
        };
        Some(words::silent(
            *end,
            phase.as_ref(),
            self.names(self.chosen?),
        ))
    }

    /// The words that say what the carrier waits for while an engine finishes: the source, or the
    /// computer the session goes to.
    pub fn waiting(&self) -> Option<String> {
        let Stage::Moving {
            notice: Some(Notice::Waiting(end)),
            ..
        } = &self.stage
        else {
            return None;
        };
        Some(match end {
            End::Source => words::fill(MOVE_WAITING_SOURCE, &[("source", &self.source)]),
            End::Target => words::fill(MOVE_WAITING_TARGET, &[("machine", self.names_of_chosen())]),
        })
    }

    fn names_of_chosen(&self) -> &str {
        self.candidate()
            .map_or("", |candidate| candidate.name.as_str())
    }

    /// The line of the progress: "Packing the work", "Sending 12 of 40 MB", and so on.
    pub fn progress(&self) -> Option<String> {
        let Stage::Moving { phase, sent, .. } = &self.stage else {
            return None;
        };
        let machine = self.names_of_chosen();
        match (phase, sent) {
            (Some(MovePhase::Sending), Some((done, total))) => Some(words::sending(*done, *total)),
            (Some(phase), _) => Some(words::phase(phase, machine)),
            // Nothing to say before the first phase: the agent is stopped only when the person
            // asked for it, and the carrier says so then.
            (None, _) => None,
        }
    }
}

/// Whether the kind of a failure (as the carrier logs it) is the engine's `pane_busy`.
fn is_busy(kind: &str) -> bool {
    serde_json::from_value::<ErrorKind>(serde_json::Value::String(kind.to_owned()))
        .is_ok_and(|kind| kind == ErrorKind::PaneBusy)
}

/// What happened when the session stayed where it was, and that nothing was lost. A release by
/// force says instead that a target that had started the session still runs it.
fn stopped_lines(cause: &Cause, names: Names<'_>) -> Vec<String> {
    let first = match cause {
        Cause::Forced => return vec![words::fill(MOVE_FORCED, &[("machine", names.machine)])],
        Cause::ChangedSinceCapture => reason_words("changed_since_prepare", names),
        Cause::Released(reason) => reason_words(reason, names),
        Cause::Cancelled => MOVE_CANCELLED.to_owned(),
        Cause::ArtifactHash | Cause::Failed(_) | Cause::NotCommitted => {
            MOVE_REFUSAL_OTHER.to_owned()
        }
    };
    vec![first, MOVE_NOTHING_LOST.to_owned()]
}

/// The words of a reason the source gave when it released itself: a refusal of the contract, or
/// the general sentence.
fn reason_words(reason: &str, names: Names<'_>) -> String {
    serde_json::from_value::<MoveRefusal>(serde_json::Value::String(reason.to_owned()))
        .ok()
        .map(|reason| MoveFinding {
            reason,
            subject: None,
            size: None,
            limit: None,
        })
        .map_or_else(
            || MOVE_REFUSAL_OTHER.to_owned(),
            |finding| words::refusal(&finding, names),
        )
}

fn paused(pause: &Pause, names: Names<'_>, move_id: Option<String>) -> Ended {
    let (text, actions) = match pause {
        Pause::Copying => (
            MOVE_PAUSED_COPYING,
            vec![Action::Finish, Action::CancelMove],
        ),
        Pause::Nowhere => (
            MOVE_PAUSED_NOWHERE,
            vec![Action::Finish, Action::CancelMove, Action::Force],
        ),
        Pause::CannotFinish => (MOVE_PAUSED_CANNOT_FINISH, vec![Action::CancelMove]),
        Pause::TooSoon => (MOVE_REFUSAL_LEASE_RUNNING, vec![Action::Force]),
        Pause::Cancelling => (MOVE_PAUSED_CANCELLING, vec![Action::CancelMove]),
        Pause::CancellingHere { committed } => (
            MOVE_PAUSED_CANCELLING_HERE,
            vec![if *committed {
                Action::Force
            } else {
                Action::CancelMove
            }],
        ),
        Pause::Committing => (MOVE_PAUSED_COMMITTING, vec![Action::CancelMove]),
    };
    Ended::Paused {
        move_id,
        lines: vec![words::fill(
            text,
            &[("machine", names.machine), ("source", names.source)],
        )],
        actions,
    }
}

#[cfg(test)]
mod tests;
