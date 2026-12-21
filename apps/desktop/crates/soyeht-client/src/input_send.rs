//! How terminal input goes to the engine, and what happens when a terminal takes none of a piece
//! (`acceptedBytes` of 0: the child is not reading and its input has no room). The same piece is
//! sent again after a wait that doubles up to a ceiling, each time as a new request (the engine
//! keeps the receipt of 0 under the old idempotency key), so what was typed later stays behind it,
//! in order. After `TERMINAL_INPUT_STALL_MS` of waiting the rest is not sent and the person is
//! told. The shared case is `contracts/vectors/input-retry.json`; the Mac and iOS clients
//! (`TerminalInputQueue`) follow the same rule.
//!
//! Each pane has a sender of its own (a thread), so a pane that is waiting never holds back the
//! commands of the window or the input of another pane, and closing it ends its input at once. A
//! pane that has had no input for a while, and has none waiting, loses its sender (the engine
//! closed the pane, or the terminal exited); the next input starts one again.

use crate::error::{Error, Result};
use soyeht_protocol::client_policy::{
    TERMINAL_INPUT_CHUNK_BYTES, TERMINAL_INPUT_RETRY_CEILING_MS, TERMINAL_INPUT_RETRY_DELAY_MS,
    TERMINAL_INPUT_STALL_MS,
};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Input a pane has waiting that its sender has not taken yet, in requests of the window.
const PANE_QUEUE: usize = 1024;

/// How long a pane with nothing waiting may have had no input before its sender ends.
const PANE_IDLE: Duration = Duration::from_secs(30);

/// The waits before a piece the terminal did not take is sent again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Schedule {
    first: Duration,
    ceiling: Duration,
    stall: Duration,
}

impl Schedule {
    /// The shared policy.
    pub(crate) const fn shared() -> Self {
        Self {
            first: Duration::from_millis(TERMINAL_INPUT_RETRY_DELAY_MS),
            ceiling: Duration::from_millis(TERMINAL_INPUT_RETRY_CEILING_MS),
            stall: Duration::from_millis(TERMINAL_INPUT_STALL_MS),
        }
    }
}

struct Waits {
    schedule: Schedule,
    next: Duration,
    waited: Duration,
}

impl Waits {
    fn new(schedule: Schedule) -> Self {
        Self {
            schedule,
            next: schedule.first,
            waited: Duration::ZERO,
        }
    }

    /// The wait before the next try, or `None` once the waits have added up to the stall.
    fn next(&mut self) -> Option<Duration> {
        if self.waited >= self.schedule.stall {
            return None;
        }
        let wait = self.next;
        self.waited += wait;
        self.next = (wait * 2).min(self.schedule.ceiling);
        Some(wait)
    }
}

/// How a send of pieces ended without a failure.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Finish {
    Sent,
    /// The pane was closed meanwhile: the rest is not sent, and nobody is told.
    Cancelled,
}

/// The size of a piece and the waits between tries of one.
pub(crate) struct Pacing {
    pub chunk: usize,
    pub schedule: Schedule,
}

/// Sends `bytes` in pieces. `send` takes a piece and returns how many of its bytes the engine
/// accepted; `wait` pauses before a piece the terminal took none of is sent again, and says false
/// when the pane was closed during the wait; `cancelled` says the same between pieces.
pub(crate) fn send_pieces(
    bytes: &[u8],
    pacing: &Pacing,
    mut send: impl FnMut(&[u8]) -> Result<usize>,
    mut wait: impl FnMut(Duration) -> bool,
    cancelled: impl Fn() -> bool,
) -> Result<Finish> {
    let mut offset = 0;
    let mut waits = Waits::new(pacing.schedule);
    while offset < bytes.len() {
        if cancelled() {
            return Ok(Finish::Cancelled);
        }
        let piece = &bytes[offset..bytes.len().min(offset + pacing.chunk)];
        let accepted = send(piece)?;
        if accepted > piece.len() {
            return Err(Error::Invalid(
                "the engine accepted an impossible number of bytes",
            ));
        }
        if accepted == 0 {
            let pause = waits.next().ok_or(Error::TerminalNotTakingInput)?;
            if !wait(pause) {
                return Ok(Finish::Cancelled);
            }
            continue;
        }
        offset += accepted;
        waits = Waits::new(pacing.schedule);
    }
    Ok(Finish::Sent)
}

/// Gives a piece to the engine: the number of its bytes accepted.
type Deliver = dyn Fn(&str, &[u8]) -> Result<usize> + Send + Sync;
/// Tells the person that input failed.
type Tell = dyn Fn(&Error) + Send + Sync;

/// One sender per pane with input to send.
pub(crate) struct PaneInputs {
    deliver: Arc<Deliver>,
    tell: Arc<Tell>,
    schedule: Schedule,
    idle: Duration,
    panes: HashMap<String, Pane>,
}

struct Pane {
    bytes: mpsc::SyncSender<Vec<u8>>,
    /// Held so that dropping the pane drops it: the sender sees that and ends, and a wait of it
    /// ends at once.
    _cancel: mpsc::Sender<()>,
    /// Inputs given to the sender and not yet finished with, sent or dropped.
    pending: Arc<AtomicUsize>,
    /// When the pane was last given input.
    last: Instant,
}

impl PaneInputs {
    pub(crate) fn new(
        deliver: impl Fn(&str, &[u8]) -> Result<usize> + Send + Sync + 'static,
        tell: impl Fn(&Error) + Send + Sync + 'static,
    ) -> Self {
        Self::with_schedule(deliver, tell, Schedule::shared())
    }

    fn with_schedule(
        deliver: impl Fn(&str, &[u8]) -> Result<usize> + Send + Sync + 'static,
        tell: impl Fn(&Error) + Send + Sync + 'static,
        schedule: Schedule,
    ) -> Self {
        Self {
            deliver: Arc::new(deliver),
            tell: Arc::new(tell),
            schedule,
            idle: PANE_IDLE,
            panes: HashMap::new(),
        }
    }

    /// Queues `bytes` for the pane, after what it already has. Never waits: the pane's queue full
    /// is `Busy`, and the caller tells the person.
    pub(crate) fn send(&mut self, pane_id: &str, bytes: Vec<u8>) -> Result<()> {
        if !self.panes.contains_key(pane_id) {
            let pane = self.start(pane_id)?;
            self.panes.insert(pane_id.to_owned(), pane);
        }
        let Some(pane) = self.panes.get_mut(pane_id) else {
            return Err(Error::Disconnected);
        };
        pane.last = Instant::now();
        pane.pending.fetch_add(1, Ordering::SeqCst);
        pane.bytes.try_send(bytes).map_err(|error| {
            pane.pending.fetch_sub(1, Ordering::SeqCst);
            Error::from(error)
        })
    }

    /// The pane was closed: what it has waiting is not sent, and a wait ends at once.
    pub(crate) fn close(&mut self, pane_id: &str) {
        self.panes.remove(pane_id);
    }

    /// How long to wait for a command before `prune_idle` is due; none while no pane has a
    /// sender.
    pub(crate) fn next_prune(&self) -> Option<Duration> {
        (!self.panes.is_empty()).then_some(self.idle)
    }

    /// Ends the sender of every pane that has no input waiting and was given none for a while:
    /// the engine closed it, or its terminal exited, and nothing else would tell this side. What
    /// has been given to a sender is never lost to this, because only a pane with nothing
    /// pending goes.
    pub(crate) fn prune_idle(&mut self) {
        let idle = self.idle;
        self.panes.retain(|_, pane| {
            pane.pending.load(Ordering::SeqCst) > 0 || pane.last.elapsed() < idle
        });
    }

    fn start(&self, pane_id: &str) -> Result<Pane> {
        let (bytes, queued) = mpsc::sync_channel(PANE_QUEUE);
        let (cancel, cancelled) = mpsc::channel();
        let pending = Arc::new(AtomicUsize::new(0));
        let sender = PaneSender {
            pane_id: pane_id.to_owned(),
            queued,
            cancelled,
            pending: Arc::clone(&pending),
            deliver: Arc::clone(&self.deliver),
            tell: Arc::clone(&self.tell),
            schedule: self.schedule,
        };
        std::thread::Builder::new()
            .name("pane-input".into())
            .spawn(move || sender.run())?;
        Ok(Pane {
            bytes,
            _cancel: cancel,
            pending,
            last: Instant::now(),
        })
    }
}

struct PaneSender {
    pane_id: String,
    queued: mpsc::Receiver<Vec<u8>>,
    cancelled: mpsc::Receiver<()>,
    pending: Arc<AtomicUsize>,
    deliver: Arc<Deliver>,
    tell: Arc<Tell>,
    schedule: Schedule,
}

impl PaneSender {
    fn is_cancelled(&self) -> bool {
        !matches!(self.cancelled.try_recv(), Err(mpsc::TryRecvError::Empty))
    }

    fn run(self) {
        // The loop ends when the pane's queue is dropped: the pane was closed or went idle.
        while let Ok(mut bytes) = self.queued.recv() {
            let mut taken = 1;
            while bytes.len() < TERMINAL_INPUT_CHUNK_BYTES {
                let Ok(more) = self.queued.try_recv() else {
                    break;
                };
                bytes.extend_from_slice(&more);
                taken += 1;
            }
            let pacing = Pacing {
                chunk: TERMINAL_INPUT_CHUNK_BYTES,
                schedule: self.schedule,
            };
            let outcome = send_pieces(
                &bytes,
                &pacing,
                |piece| (self.deliver)(&self.pane_id, piece),
                // A cancel, or the pane dropped, ends the wait before its time.
                |pause| {
                    matches!(
                        self.cancelled.recv_timeout(pause),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    )
                },
                || self.is_cancelled(),
            );
            match outcome {
                Ok(Finish::Sent) => {}
                Ok(Finish::Cancelled) => return,
                Err(error) => {
                    // What was typed meanwhile would go out after a gap, so it is not sent, and
                    // the person is told once.
                    while self.queued.try_recv().is_ok() {
                        taken += 1;
                    }
                    (self.tell)(&error);
                }
            }
            self.pending.fetch_sub(taken, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{millis, vector};
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    fn sent_pieces(
        bytes: &[u8],
        chunk: usize,
        mut send: impl FnMut(&[u8]) -> Result<usize>,
        mut wait: impl FnMut(Duration),
    ) -> Result<Finish> {
        let pacing = Pacing {
            chunk,
            schedule: Schedule::shared(),
        };
        send_pieces(
            bytes,
            &pacing,
            &mut send,
            |duration| {
                wait(duration);
                true
            },
            || false,
        )
    }

    #[test]
    fn a_terminal_that_takes_nothing_is_retried_on_the_shared_waits_and_then_reported() {
        let vector = vector("input-retry");
        let mut requests = 0;
        let mut waited = Vec::new();
        let outcome = sent_pieces(
            b"pasted",
            16,
            |_| {
                requests += 1;
                Ok(0)
            },
            |wait| waited.push(wait.as_millis()),
        );
        assert!(matches!(outcome, Err(Error::TerminalNotTakingInput)));
        assert_eq!(waited, millis(&vector["waitsMs"]));
        assert_eq!(
            requests,
            usize::try_from(vector["requestsBeforeGivingUp"].as_u64().unwrap()).unwrap()
        );
        assert_eq!(
            u128::from(TERMINAL_INPUT_STALL_MS),
            u128::from(vector["stallMs"].as_u64().unwrap())
        );
    }

    #[test]
    fn a_piece_taken_after_a_wait_goes_on_in_order_with_the_waits_started_over() {
        let mut answers = [0, 0, 4, 0, 2].into_iter();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        let mut waits = 0;
        sent_pieces(
            b"abcdef",
            4,
            |piece| {
                sent.push(piece.to_vec());
                Ok(answers.next().unwrap())
            },
            |_| waits += 1,
        )
        .unwrap();
        assert_eq!(
            sent,
            [
                b"abcd".to_vec(),
                b"abcd".to_vec(),
                b"abcd".to_vec(),
                b"ef".to_vec(),
                b"ef".to_vec()
            ]
        );
        assert_eq!(waits, 3);
    }

    #[test]
    fn more_bytes_than_were_sent_is_an_error_and_is_not_retried() {
        let mut requests = 0;
        let outcome = sent_pieces(
            b"ab",
            16,
            |_| {
                requests += 1;
                Ok(3)
            },
            |_| panic!("waited"),
        );
        assert!(matches!(outcome, Err(Error::Invalid(_))));
        assert_eq!(requests, 1);
    }

    #[test]
    fn a_failure_of_the_request_ends_the_input_at_once() {
        let outcome = sent_pieces(
            b"ab",
            16,
            |_| Err(Error::Disconnected),
            |_| panic!("waited"),
        );
        assert!(matches!(outcome, Err(Error::Disconnected)));
    }

    /// Every piece each pane was given, and what was told.
    #[derive(Default)]
    struct Log {
        delivered: Mutex<Vec<(String, Vec<u8>)>>,
        told: Mutex<Vec<String>>,
    }

    impl Log {
        fn to(&self, pane: &str) -> Vec<Vec<u8>> {
            let delivered = self.delivered.lock().unwrap();
            delivered
                .iter()
                .filter(|(to, _)| to == pane)
                .map(|(_, bytes)| bytes.clone())
                .collect()
        }
    }

    /// Inputs that give each piece to `answer` after logging it. A short schedule, so a stall
    /// takes a moment.
    fn inputs(
        log: &Arc<Log>,
        answer: impl Fn(&str, &[u8]) -> Result<usize> + Send + Sync + 'static,
        schedule: Schedule,
        told: mpsc::Sender<String>,
    ) -> PaneInputs {
        let (for_deliver, for_tell) = (Arc::clone(log), Arc::clone(log));
        PaneInputs::with_schedule(
            move |pane, piece| {
                for_deliver
                    .delivered
                    .lock()
                    .unwrap()
                    .push((pane.to_owned(), piece.to_vec()));
                answer(pane, piece)
            },
            move |error| {
                for_tell.told.lock().unwrap().push(error.to_string());
                told.send(error.to_string()).unwrap();
            },
            schedule,
        )
    }

    /// A log, inputs where the pane "stuck" takes nothing and every other pane takes all, and
    /// what the inputs tell.
    fn rig(schedule: Schedule) -> (Arc<Log>, PaneInputs, mpsc::Receiver<String>) {
        let log = Arc::new(Log::default());
        let (told, heard) = mpsc::channel();
        let inputs = inputs(
            &log,
            |pane, piece| Ok(if pane == "stuck" { 0 } else { piece.len() }),
            schedule,
            told,
        );
        (log, inputs, heard)
    }

    fn millis_schedule(first: u64, ceiling: u64, stall: u64) -> Schedule {
        Schedule {
            first: Duration::from_millis(first),
            ceiling: Duration::from_millis(ceiling),
            stall: Duration::from_millis(stall),
        }
    }

    fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        done()
    }

    #[test]
    fn a_stalled_pane_drops_its_queued_input_and_tells_once_while_another_pane_is_not_delayed() {
        let (log, mut inputs, heard) = rig(millis_schedule(40, 40, 400));
        inputs.send("stuck", b"first".to_vec()).unwrap();
        // Queued behind the first, which the pane is still trying.
        assert!(within(Duration::from_secs(2), || !log
            .to("stuck")
            .is_empty()));
        inputs.send("stuck", b"second".to_vec()).unwrap();
        inputs.send("other", b"typed".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("other").len() == 1));
        // The other pane had its input while the stuck one was still trying.
        assert!(heard.try_recv().is_err());
        assert_eq!(log.to("other"), [b"typed".to_vec()]);
        // The stalled pane is told once, with the shared words.
        let message = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            message,
            soyeht_protocol::client_policy::TERMINAL_NOT_TAKING_INPUT
        );
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err());
        // Only the first input was ever tried: the second was dropped, not sent in a later stall.
        assert!(log.to("stuck").iter().all(|piece| piece == b"first"));
        // The pane takes input again afterwards, as a new attempt.
        inputs.send("other", b"more".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("other").len() == 2));
    }

    #[test]
    fn closing_a_pane_in_the_middle_of_a_wait_ends_its_input_at_once() {
        // A stall far longer than the test: only the close can end the wait.
        let (log, mut inputs, heard) = rig(millis_schedule(30, 30, 60_000));
        inputs.send("stuck", b"waiting".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("stuck").len() >= 2));
        let closing = Instant::now();
        inputs.close("stuck");
        // The sender is gone: nothing more is delivered and nobody is told.
        std::thread::sleep(Duration::from_millis(150));
        let after = log.to("stuck").len();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(log.to("stuck").len(), after);
        assert!(heard.try_recv().is_err());
        assert!(closing.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_pane_with_no_input_for_a_while_loses_its_sender_and_gets_one_again_on_demand() {
        let (log, mut inputs, _heard) = rig(millis_schedule(30, 30, 60_000));
        inputs.idle = Duration::from_millis(80);
        assert_eq!(inputs.next_prune(), None);
        inputs.send("quiet", b"one".to_vec()).unwrap();
        inputs.send("stuck", b"waiting".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("quiet").len() == 1));
        assert_eq!(inputs.next_prune(), Some(inputs.idle));
        std::thread::sleep(Duration::from_millis(150));
        inputs.prune_idle();
        // The quiet pane is gone; the one still trying to send keeps its sender.
        assert!(!inputs.panes.contains_key("quiet"));
        assert!(inputs.panes.contains_key("stuck"));
        inputs.send("quiet", b"two".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("quiet").len() == 2));
        assert_eq!(log.to("quiet"), [b"one".to_vec(), b"two".to_vec()]);
    }

    #[test]
    fn a_failure_of_the_request_drops_the_pane_queue_and_tells_once() {
        let log = Arc::new(Log::default());
        let (told, heard) = mpsc::channel();
        let mut inputs = inputs(
            &log,
            |_, _| {
                std::thread::sleep(Duration::from_millis(100));
                Err(Error::Disconnected)
            },
            Schedule::shared(),
            told,
        );
        inputs.send("pane", b"first".to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || !log
            .to("pane")
            .is_empty()));
        inputs.send("pane", b"second".to_vec()).unwrap();
        inputs.send("pane", b"third".to_vec()).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        assert!(heard.recv_timeout(Duration::from_millis(400)).is_err());
        assert_eq!(log.to("pane"), [b"first".to_vec()]);
    }
}
