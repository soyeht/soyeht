//! The answer to a harness that asks whether its reports are read (ADR 0211).
//!
//! Claude Code reports its state only when the terminal answers its question (`ESC ] 7501 ; ?`)
//! within about a second and a half of its start, and Antigravity asks the same. The engine answers,
//! and only a harness known to ask: a
//! question makes one read of the foreground of its pane, and the answer is a guarded input that
//! names the process that read found (ADR 0205). An answer nobody reads would stay as text at the
//! person's prompt, so whenever something is not as it should be nothing is written, and nothing is
//! tried again.
//!
//! The answer is not input of the person: it goes straight to the supervisor, so it marks no
//! draft, ends no question a hook told, gives no size back and is in no record of inputs. It takes
//! its turn among the sends to the process, so it never lands inside a paste of the engine. It can
//! land inside a paste of a person, whose bytes reach the engine as several inputs.

use crate::{
    core::Core,
    errors::{self, Error, Result},
    ports::Clock,
    supervisor_handle::{Supervisor, Turn},
    terminal_foreground::{Scan, Scanned},
    tick_due::{Next, within_ms},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use soyeht_ptyd::{
    wire::{Request, Response},
    wire_kind,
};
use std::{collections::BTreeSet, io, sync::Arc};

/// How long after a question was read its answer may still be written.
const IN_TIME_MS: i64 = 1_000;
/// The shortest time between two reads of a pane's foreground that questions cause.
const PACE_MS: i64 = 1_000;
/// How many processes of a pane are remembered as answered; the oldest is forgotten first.
const REMEMBERED: usize = 16;
pub(super) const NOT_ANSWERED: &str = "engine.terminal_status_not_answered";

/// A question found in the output of a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Question {
    /// How the sequence ended, which is how its answer ends.
    pub(super) by_bell: bool,
    /// When the engine read it.
    pub(super) read_ms: i64,
}

impl Question {
    fn answer(self) -> &'static [u8] {
        if self.by_bell {
            b"\x1b]7501;?\x07"
        } else {
            b"\x1b]7501;?\x1b\\"
        }
    }

    /// A clock that was set back makes it late, never early.
    fn is_in_time(self, now: i64) -> bool {
        within_ms(now, self.read_ms, IN_TIME_MS)
    }
}

/// What is held of the questions of one pane.
#[derive(Default)]
pub(super) struct Questions {
    /// The newest one that no read of the foreground has taken yet.
    waiting: Option<Question>,
    /// When the last read for a question started.
    asked_ms: Option<i64>,
    /// The processes that were answered or refused: each gets one try. This is the engine's
    /// memory, so after a restart of the engine a process may be answered once more.
    done: Vec<u32>,
}

impl Questions {
    /// What outlives a lost link to the supervisor: the process is still the one it was.
    pub(super) fn after_a_lost_link(self) -> Self {
        Self {
            waiting: None,
            ..self
        }
    }

    /// Whether the waiting question may be looked at now.
    fn is_due(&self, now: i64) -> bool {
        self.waiting.is_some()
            && !self
                .asked_ms
                .is_some_and(|asked| within_ms(now, asked, PACE_MS))
    }

    /// When the waiting question may be looked at.
    fn due(&self, next: &mut Next, now: i64) {
        if self.waiting.is_some() {
            next.after_ms(now, self.asked_ms, PACE_MS);
        }
    }

    #[cfg(test)]
    pub(super) fn was_tried(&self, pid: u32) -> bool {
        self.done.contains(&pid)
    }

    fn tried(&mut self, pid: u32) {
        if self.done.len() >= REMEMBERED {
            self.done.remove(0);
        }
        self.done.push(pid);
    }
}

fn job(pane_id: &str) -> String {
    format!("terminal.status-answer:{pane_id}")
}

/// One try, off the Core lock.
struct Try {
    scan: Scan,
    /// The processes that had theirs.
    done: Vec<u32>,
    answer: Answer,
}

/// What it takes to write the answer.
struct Answer {
    supervisor: Supervisor,
    /// Its place among the sends to the process, held from the start of the try.
    turn: Turn,
    clock: Arc<dyn Clock>,
    instance_id: String,
    question: Question,
    key: String,
}

/// How a try ended.
struct Tried {
    scanned: Result<Scanned>,
    /// The process that has had its one try now, and what came of it.
    process: Option<(u32, Result<()>)>,
}

impl Try {
    fn run(self) -> Tried {
        let scanned = self.scan.run();
        // The turn is waited for whole, also when nothing is written or past the time of the
        // answer: ending it early would let the sends behind it pass the ones ahead.
        self.answer.turn.wait();
        // A read that failed names no process; `finish` settles its error.
        let front = scanned.iter().find_map(Scanned::only_front);
        let process = front
            .filter(|front| front.asks_first && !self.done.contains(&front.pid))
            .map(|front| (front.pid, self.answer.write(front.pid)));
        Tried { scanned, process }
    }
}

impl Answer {
    fn write(&self, pid: u32) -> Result<()> {
        if !self.question.is_in_time(self.clock.now_ms()) {
            return Err(errors::io(io::ErrorKind::TimedOut.into()));
        }
        let answer = self.question.answer();
        let written = self.supervisor.call(Request::GuardedInput {
            instance_id: self.instance_id.clone(),
            bytes: STANDARD.encode(answer),
            operation_key: self.key.clone(),
            fingerprint: format!("{:x}", Sha256::digest(answer)),
            expected_pid: pid,
        });
        match written {
            Ok(Response::Accepted { bytes }) if bytes == answer.len() => Ok(()),
            Ok(Response::Accepted { .. }) => Err(errors::io(io::ErrorKind::WriteZero.into())),
            Ok(_) => Err(errors::ptyd_unavailable("Invalid input receipt")),
            // The terminal does not run the process any more (ADR 0205).
            Err(Error::Supervisor(soyeht_ptyd::Error::Remote { kind, .. }))
                if kind == wire_kind::FOREGROUND_CHANGED =>
            {
                Err(errors::stale_reference("Another program has the terminal"))
            }
            Err(error) => Err(error),
        }
    }
}

/// Takes in a question the pane printed. Where no answer may be written it is passed over, which is
/// no failure: on a system that was not measured, and with a supervisor that cannot guard an input
/// or say what runs.
pub(super) fn arrived(core: &mut Core, id: &str, question: Question) {
    let guarded = core.supervisor().is_ok_and(|link| link.guards_input());
    if !guarded || !core.hooks.answers_status_questions() {
        return;
    }
    if let Some(tracker) = core.terminal_status_mut().trackers.get_mut(id) {
        tracker.questions.waiting = Some(question);
        look_at(core, id);
    }
}

/// Looks at the question that waits in the pane, if its time has come: reads the foreground
/// and answers the harness that needs it. A try that cannot start is logged and given up; it
/// keeps nothing else of the pane back.
fn look_at(core: &mut Core, id: &str) {
    if let Err(error) = start(core, id) {
        core.settle_supervisor_call(NOT_ANSWERED, Err(error));
    }
}

fn start(core: &mut Core, id: &str) -> Result<()> {
    let now = core.now_ms();
    let job = job(id);
    let accepted = core.background.accepts(&job);
    let service = core.terminal_status_mut();
    let Some(tracker) = service.trackers.get_mut(id) else {
        return Ok(());
    };
    if !accepted || !tracker.questions.is_due(now) {
        return Ok(());
    }
    let Some(question) = tracker.questions.waiting.take() else {
        return Ok(());
    };
    tracker.questions.asked_ms = Some(now);
    let (instance_id, done) = (tracker.instance_id.clone(), tracker.questions.done.clone());
    let started = prepare(core, id, &instance_id, question, done);
    let Some(tried) = started? else {
        return Ok(());
    };
    let (used, key) = (tried.answer.supervisor.clone(), tried.answer.key.clone());
    let pane_id = id.to_owned();
    core.spawn_prompt_background(
        job,
        move || Ok(tried.run()),
        move |core, tried| finish(core, &pane_id, &instance_id, &used, key, tried?),
        |_| true,
    )
}

/// What a try takes along, or `None` when the pane is not one that is read, or when the link was
/// replaced while the question waited by one that cannot guard an input.
fn prepare(
    core: &mut Core,
    id: &str,
    instance_id: &str,
    question: Question,
    done: Vec<u32>,
) -> Result<Option<Try>> {
    let supervisor = core.supervisor()?;
    if !supervisor.guards_input() {
        return Ok(None);
    }
    let targets = core.foreground_targets(Some(&BTreeSet::from([id.to_owned()])))?;
    if targets.is_empty() {
        return Ok(None);
    }
    let Some(scan) = core.start_scan(targets, false)? else {
        return Ok(None);
    };
    Ok(Some(Try {
        scan,
        done,
        answer: Answer {
            supervisor,
            turn: core.turn(&[instance_id]),
            clock: Arc::clone(&core.clock),
            instance_id: instance_id.to_owned(),
            question,
            key: format!("status-answer:{}", uuid::Uuid::new_v4()),
        },
    }))
}

fn finish(
    core: &mut Core,
    id: &str,
    instance_id: &str,
    used: &Supervisor,
    key: String,
    tried: Tried,
) -> Result<()> {
    if let Some((pid, result)) = tried.process {
        // The pane may have been closed, or have another process, since the try began: then there
        // is nothing to remember it for.
        if let Some(tracker) = core.terminal_status_mut().trackers.get_mut(id)
            && tracker.instance_id == instance_id
        {
            tracker.questions.tried(pid);
        }
        // Its receipt is let go whatever came of it: a part of the answer leaves one too, and
        // letting go of one that is not there is nothing to the supervisor.
        core.send_later(Request::ConfirmInput { operation_key: key });
        let settled = core.settle_supervisor(used, result);
        core.settle_supervisor_call(NOT_ANSWERED, settled);
    }
    // It was a read of the foreground like any other: the harness and its reports are told.
    core.finish_foreground(used, tried.scanned, &[id.to_owned()])
}

/// The tick's part: the questions that waited for their pane's next read.
pub(super) fn advance(core: &mut Core) {
    let now = core.now_ms();
    let trackers = core.terminal_status().trackers.iter();
    let due: Vec<String> = trackers
        .filter(|(_, tracker)| tracker.questions.is_due(now))
        .map(|(id, _)| id.clone())
        .collect();
    for id in due {
        look_at(core, &id);
    }
}

pub(super) fn due(core: &Core, next: &mut Next, now: i64) {
    for (id, tracker) in &core.terminal_status().trackers {
        // The end of a try runs the tick, and one that failed is not tried at once again.
        if core.background.accepts(&job(id)) {
            tracker.questions.due(next, now);
        }
    }
}
