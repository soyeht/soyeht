//! A move as the sheet runs it (contract 26, section 10.2): one thread that holds the carrier of
//! the move for as long as the sheet or the banner of that move is open, takes the person's
//! choices as commands and tells the window what happens as updates. Each call of the carrier
//! (`run`, and each `finish`) has its own thread and its own [`Control`], and **one call is the
//! person's at a time**: a new call cancels the one before it, so a force can be asked while a run
//! is waiting for the target, and the run ends rather than waiting for ever. The call that ended
//! because a later one began says nothing to the window (neither its `Ended` nor its reports would
//! overwrite what the later call is showing), and the person's "Cancel" always reaches the call
//! that is current. Cancelling a call is not the end of its thread: it runs its undo (`move.cancel`
//! on the engines) while the new call runs. `check` only reads, and runs beside any of them.

use super::{
    carrier::{Carrier, Checked, Choice, Control, Party},
    machine::{Machine, Time, Wall},
    outcome::{Outcome, Report},
    start::Decision,
};
use soyeht_protocol::{MovePeer, MovePushResult};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

/// One end of a move: the engine, and who this computer says it is to the other end.
pub struct Side {
    pub machine: Arc<dyn Machine + Send>,
    pub peer: MovePeer,
}

/// What the carrier tells the window; `index` is the target it is about, in the order the mover
/// was opened with.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// What `move.check` found for a target, or what refused.
    Checked {
        index: usize,
        answer: Result<Box<Checked>, Box<Outcome>>,
    },
    /// The phase and the bytes of the move that runs, and an engine that does not answer.
    Report { index: usize, report: Report },
    /// How a run, or a call to finish one, ended.
    Ended { index: usize, outcome: Outcome },
    /// "Push the branch" ended: the branch is on its origin, or why it is not.
    Pushed(Result<MovePushResult, Box<Outcome>>),
}

enum Command {
    Check {
        pane_id: String,
        /// Which targets to ask; `None` asks every target.
        targets: Option<Vec<usize>>,
    },
    Push(String),
    Run {
        index: usize,
        choice: Choice,
    },
    Finish {
        index: usize,
        move_id: String,
        choice: Choice,
        decision: Decision,
    },
    NoteCommitted {
        index: usize,
        move_id: String,
    },
    Cancel,
}

/// The handle the window holds. Dropping it ends the thread once the call that runs is over: a
/// move the person closed the sheet on goes on.
pub struct Mover {
    commands: mpsc::Sender<Command>,
}

impl Mover {
    /// Starts the thread over `source` and the machines the person could move to. `deliver` is
    /// called from the threads of the carrier, so it only hands the update to the window.
    pub fn open(
        source: Side,
        targets: Vec<Side>,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Self {
        Self::open_timed(source, targets, Arc::new(Wall), deliver)
    }

    /// [`open`](Self::open) by the time `time` tells and waits, which a test makes virtual.
    pub(super) fn open_timed(
        source: Side,
        targets: Vec<Side>,
        time: Arc<dyn Time + Send>,
        deliver: impl Fn(Update) + Send + Sync + 'static,
    ) -> Self {
        let (commands, queue) = mpsc::channel();
        std::thread::spawn(move || serve(&source, &targets, &*time, &deliver, &queue));
        Self { commands }
    }

    /// Asks every target whether the pane can move to it (step 1 of section 10.1).
    pub fn check(&self, pane_id: &str) {
        self.send(Command::Check {
            pane_id: pane_id.to_owned(),
            targets: None,
        });
    }

    /// Asks only `targets` whether the pane can move to them; other targets keep their answers and
    /// running checks.
    pub fn check_targets(&self, pane_id: &str, targets: Vec<usize>) {
        self.send(Command::Check {
            pane_id: pane_id.to_owned(),
            targets: Some(targets),
        });
    }

    /// "Push the branch": the source pushes the pane's branch to its origin.
    pub fn push(&self, pane_id: &str) {
        self.send(Command::Push(pane_id.to_owned()));
    }

    /// Steps 3 to 8 for a new move to the target `index`.
    pub fn run(&self, index: usize, choice: Choice) {
        self.send(Command::Run { index, choice });
    }

    /// What the person chose for a move that is open (section 10.5).
    pub fn finish(&self, index: usize, move_id: &str, choice: Choice, decision: Decision) {
        self.send(Command::Finish {
            index,
            move_id: move_id.to_owned(),
            choice,
            decision,
        });
    }

    /// Records that the source's own record already says `move_id` is `committed`.
    pub fn note_committed(&self, index: usize, move_id: &str) {
        self.send(Command::NoteCommitted {
            index,
            move_id: move_id.to_owned(),
        });
    }

    /// The person's "Cancel" of the call that runs.
    pub fn cancel(&self) {
        self.send(Command::Cancel);
    }

    fn send(&self, command: Command) {
        // A thread that has ended has nothing left to tell; the window already has its last update.
        self.commands.send(command).unwrap_or_default();
    }
}

/// What a carrier tells the window, and with which call's control.
type Told<'a> = Box<dyn Fn(&Control, Report) + Sync + 'a>;

fn serve(
    source: &Side,
    targets: &[Side],
    time: &dyn Time,
    deliver: &(dyn Fn(Update) + Send + Sync),
    queue: &mpsc::Receiver<Command>,
) {
    let running = Calls::default();
    let running = &running;
    let checks = Mutex::new(vec![0u64; targets.len()]);
    let checks = &checks;
    // A report says which call made it, by the control of the call, so a thread the call starts
    // tells it as the call's own.
    let reports: Vec<Told<'_>> = (0..targets.len())
        .map(|index| {
            Box::new(move |control: &Control, report| {
                running.deliver_if_current(control.number(), || {
                    deliver(Update::Report { index, report });
                });
            }) as Told<'_>
        })
        .collect();
    let carriers: Vec<Carrier<'_>> = targets
        .iter()
        .zip(&reports)
        .map(|(target, report)| {
            Carrier::new(
                Party {
                    machine: &*source.machine,
                    peer: source.peer.clone(),
                },
                Party {
                    machine: &*target.machine,
                    peer: target.peer.clone(),
                },
                time,
                report.as_ref(),
            )
        })
        .collect();
    std::thread::scope(|scope| {
        while let Ok(command) = queue.recv() {
            match command {
                Command::Check { pane_id, targets } => {
                    let indices: Vec<usize> = match targets {
                        Some(indices) => indices
                            .into_iter()
                            .filter(|&index| index < carriers.len())
                            .collect(),
                        None => (0..carriers.len()).collect(),
                    };
                    for index in indices {
                        let round = {
                            let mut rounds = checks.lock().unwrap_or_else(PoisonError::into_inner);
                            rounds[index] += 1;
                            rounds[index]
                        };
                        let carrier = &carriers[index];
                        let pane_id = pane_id.clone();
                        scope.spawn(move || {
                            let answer = carrier.check(&pane_id).map(Box::new);
                            let rounds = checks.lock().unwrap_or_else(PoisonError::into_inner);
                            if rounds[index] == round {
                                deliver(Update::Checked { index, answer });
                            }
                        });
                    }
                }
                Command::Push(pane_id) => {
                    // The source is the same for every carrier: the first one asks it.
                    if let Some(carrier) = carriers.first() {
                        scope.spawn(move || {
                            deliver(Update::Pushed(carrier.push(&pane_id)));
                        });
                    }
                }
                Command::Run { index, choice } => {
                    call(
                        scope,
                        &carriers,
                        running,
                        deliver,
                        index,
                        move |carrier, control| carrier.run(control, &choice),
                    );
                }
                Command::Finish {
                    index,
                    move_id,
                    choice,
                    decision,
                } => {
                    call(
                        scope,
                        &carriers,
                        running,
                        deliver,
                        index,
                        move |carrier, control| {
                            carrier.finish(control, &move_id, &choice, decision)
                        },
                    );
                }
                Command::NoteCommitted { index, move_id } => {
                    if let Some(carrier) = carriers.get(index) {
                        carrier.note_committed(&move_id);
                    }
                }
                Command::Cancel => {
                    running.cancel_current();
                }
            }
        }
    });
}

/// The call of the carrier that is the person's now: its control, and its number among the calls.
#[derive(Default)]
struct Calls {
    current: Mutex<(u64, Option<Arc<Control>>)>,
}

impl Calls {
    /// Starts a call: the one before it is cancelled, and the new one has the control a cancel of
    /// the person reaches.
    fn begin(&self) -> (u64, Arc<Control>) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let number = current.0 + 1;
        let control = Arc::new(Control::numbered(number));
        if let Some(before) = current.1.replace(Arc::clone(&control)) {
            before.cancel();
        }
        current.0 = number;
        (number, control)
    }

    fn cancel_current(&self) {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(control) = &current.1 {
            control.cancel();
        }
    }

    /// Tells the window by `send`, unless a call began since call `number` (a thread that is not a
    /// call's has none and is always heard). The check and the send are under one lock, so a call
    /// that begins cannot come between them: `send` only hands the update to the window.
    fn deliver_if_current(&self, number: Option<u64>, send: impl FnOnce()) {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if number.is_none_or(|number| number == current.0) {
            send();
        }
    }
}

/// A call of the carrier of the target `index`, on a thread of its own with a control of its own,
/// whose end is told to the window unless a later call took its place.
fn call<'scope, 'env, F>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    carriers: &'env [Carrier<'env>],
    running: &'env Calls,
    deliver: &'env (dyn Fn(Update) + Send + Sync),
    index: usize,
    work: F,
) where
    F: FnOnce(&Carrier<'env>, &Control) -> Outcome + Send + 'scope,
{
    let Some(carrier) = carriers.get(index) else {
        return;
    };
    let (number, control) = running.begin();
    scope.spawn(move || {
        let outcome = work(carrier, &control);
        running.deliver_if_current(Some(number), || deliver(Update::Ended { index, outcome }));
    });
}

#[cfg(test)]
pub(super) mod tests;
