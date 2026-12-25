//! How terminal input goes to the engine, and what happens when a piece fails to land.
//!
//! When the connection drops or a reply does not arrive in time, the sender waits for the
//! connection to come back and sends the very same request again with the same idempotency key (up
//! to `SEND_ATTEMPTS` sends in all), so the engine never types the piece twice. Any other error
//! ends the pane's queue at once.
//!
//! When a terminal takes none of a piece (`acceptedBytes` of 0: the child is not reading and its
//! input has no room), the piece is sent again after a wait that doubles up to a ceiling, each
//! time as a new request with a new idempotency key (the engine keeps the receipt of 0 under the
//! old key), so what was typed later stays behind it, in order. After `TERMINAL_INPUT_STALL_MS`
//! of waiting the rest is not sent and the person is told. The shared case is
//! `contracts/vectors/input-retry.json`; the Mac and iOS clients (`TerminalInputQueue`) follow
//! the same rules.
//!
//! Each pane has a sender of its own (a thread), so a pane that is waiting never holds back the
//! commands of the window or the input of another pane, and closing it ends its input at once. A
//! pane that has had no input for a while, and has none waiting, loses its sender (the engine
//! closed the pane, or the terminal exited); the next input starts one again.

use crate::{
    commands,
    error::{Error, Result},
};
use soyeht_protocol::{
    Request,
    client_policy::{
        TERMINAL_INPUT_CHUNK_BYTES, TERMINAL_INPUT_RETRY_CEILING_MS, TERMINAL_INPUT_RETRY_DELAY_MS,
        TERMINAL_INPUT_STALL_MS,
    },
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

/// How many times one request is sent when the connection drops or times out, and how long to
/// wait for the connection to come back; the Swift `TerminalInputQueue` has the same.
const SEND_ATTEMPTS: usize = 3;
const RECONNECT_WAIT: Duration = Duration::from_secs(12);
const RECONNECT_POLL: Duration = Duration::from_millis(100);

/// The waits before a piece is sent again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Schedule {
    first: Duration,
    ceiling: Duration,
    stall: Duration,
    reconnect_wait: Duration,
    reconnect_poll: Duration,
}

impl Schedule {
    /// The shared policy.
    pub(crate) const fn shared() -> Self {
        Self {
            first: Duration::from_millis(TERMINAL_INPUT_RETRY_DELAY_MS),
            ceiling: Duration::from_millis(TERMINAL_INPUT_RETRY_CEILING_MS),
            stall: Duration::from_millis(TERMINAL_INPUT_STALL_MS),
            reconnect_wait: RECONNECT_WAIT,
            reconnect_poll: RECONNECT_POLL,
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

fn can_retry(error: &Error) -> bool {
    matches!(error, Error::Disconnected | Error::Timeout(_))
}

/// Whether the connection came back in the time it may take; `None` when the pane was closed
/// meanwhile.
fn wait_for_connection(
    schedule: &Schedule,
    wait: &mut impl FnMut(Duration) -> bool,
    is_connected: &impl Fn() -> bool,
) -> Option<bool> {
    let mut waited = Duration::ZERO;
    while !is_connected() {
        if waited >= schedule.reconnect_wait {
            return Some(false);
        }
        if !wait(schedule.reconnect_poll) {
            return None;
        }
        waited += schedule.reconnect_poll;
    }
    Some(true)
}

/// Sends one built request up to `SEND_ATTEMPTS` times on connection loss or timeout. `None` means
/// the pane closed during the wait.
fn send_request(
    request: &Request,
    schedule: &Schedule,
    send: &mut impl FnMut(&Request) -> Result<usize>,
    wait: &mut impl FnMut(Duration) -> bool,
    is_connected: &impl Fn() -> bool,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<usize>> {
    for attempt in 0..SEND_ATTEMPTS {
        if cancelled() {
            return Ok(None);
        }
        match send(request) {
            Ok(accepted) => return Ok(Some(accepted)),
            Err(error) if can_retry(&error) && attempt + 1 < SEND_ATTEMPTS => {
                match wait_for_connection(schedule, wait, is_connected) {
                    Some(true) => {}
                    Some(false) => return Err(error),
                    None => return Ok(None),
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(Error::Disconnected)
}

/// Sends `bytes` to `pane_id` in pieces. `send` delivers one built request and returns how many of
/// its bytes the engine accepted; `wait` pauses before a retry and says false when the pane closed
/// during the wait; `is_connected` says whether a connection is up; `cancelled` says the same
/// between steps.
pub(crate) fn send_pieces(
    pane_id: &str,
    bytes: &[u8],
    pacing: &Pacing,
    mut send: impl FnMut(&Request) -> Result<usize>,
    mut wait: impl FnMut(Duration) -> bool,
    is_connected: impl Fn() -> bool,
    cancelled: impl Fn() -> bool,
) -> Result<Finish> {
    let mut offset = 0;
    let mut waits = Waits::new(pacing.schedule);
    while offset < bytes.len() {
        if cancelled() {
            return Ok(Finish::Cancelled);
        }
        let piece = &bytes[offset..bytes.len().min(offset + pacing.chunk)];
        let request = commands::input_request(pane_id, piece);
        let Some(accepted) = send_request(
            &request,
            &pacing.schedule,
            &mut send,
            &mut wait,
            &is_connected,
            &cancelled,
        )?
        else {
            return Ok(Finish::Cancelled);
        };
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

/// Gives a built `pane.input` request to the engine: the number of its bytes accepted.
type Deliver = dyn Fn(&Request) -> Result<usize> + Send + Sync;
/// Whether the client has a connection to send on.
type Connected = dyn Fn() -> bool + Send + Sync;
/// Tells the person that input failed.
type Tell = dyn Fn(&Error) + Send + Sync;

/// One sender per pane with input to send.
pub(crate) struct PaneInputs {
    deliver: Arc<Deliver>,
    connected: Arc<Connected>,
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
        deliver: impl Fn(&Request) -> Result<usize> + Send + Sync + 'static,
        connected: impl Fn() -> bool + Send + Sync + 'static,
        tell: impl Fn(&Error) + Send + Sync + 'static,
    ) -> Self {
        Self::with_schedule(deliver, connected, tell, Schedule::shared())
    }

    fn with_schedule(
        deliver: impl Fn(&Request) -> Result<usize> + Send + Sync + 'static,
        connected: impl Fn() -> bool + Send + Sync + 'static,
        tell: impl Fn(&Error) + Send + Sync + 'static,
        schedule: Schedule,
    ) -> Self {
        Self {
            deliver: Arc::new(deliver),
            connected: Arc::new(connected),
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
            connected: Arc::clone(&self.connected),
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
    connected: Arc<Connected>,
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
                &self.pane_id,
                &bytes,
                &pacing,
                |request| (self.deliver)(request),
                // A cancel, or the pane dropped, ends the wait before its time.
                |pause| {
                    matches!(
                        self.cancelled.recv_timeout(pause),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    )
                },
                || (self.connected)(),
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
    use crate::testing::{millis, refused, vector};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use soyeht_protocol::ErrorKind;
    use std::{
        collections::HashSet,
        sync::{Mutex, atomic::AtomicBool},
        time::{Duration, Instant},
    };

    fn unpack(request: &Request) -> (&str, Vec<u8>, &str) {
        let Request::PaneInput(params) = request else {
            panic!("expected pane.input");
        };
        let bytes = STANDARD.decode(&params.bytes).unwrap();
        (&params.pane_id, bytes, &params.idempotency_key)
    }

    fn sent_pieces(
        bytes: &[u8],
        chunk: usize,
        mut send: impl FnMut(&[u8], &str) -> Result<usize>,
        mut wait: impl FnMut(Duration),
    ) -> Result<Finish> {
        let pacing = Pacing {
            chunk,
            schedule: Schedule::shared(),
        };
        send_pieces(
            "p",
            bytes,
            &pacing,
            |request| {
                let (_, piece, key) = unpack(request);
                send(&piece, key)
            },
            |duration| {
                wait(duration);
                true
            },
            || true,
            || false,
        )
    }

    #[test]
    fn a_terminal_that_takes_nothing_is_retried_on_the_shared_waits_and_then_reported() {
        let vector = vector("input-retry");
        let mut keys = HashSet::new();
        let mut requests = 0;
        let mut waited = Vec::new();
        let outcome = sent_pieces(
            b"pasted",
            16,
            |_, key| {
                keys.insert(key.to_owned());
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
        assert_eq!(keys.len(), requests);
        assert_eq!(
            u128::from(TERMINAL_INPUT_STALL_MS),
            u128::from(vector["stallMs"].as_u64().unwrap())
        );
    }

    #[test]
    fn a_piece_taken_after_a_wait_goes_on_in_order_with_the_waits_started_over() {
        let mut answers = [0, 0, 4, 0, 2].into_iter();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        let mut keys = HashSet::new();
        let mut waits = 0;
        sent_pieces(
            b"abcdef",
            4,
            |piece, key| {
                sent.push(piece.to_vec());
                keys.insert(key.to_owned());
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
        assert_eq!(keys.len(), sent.len());
        assert_eq!(waits, 3);
    }

    #[test]
    fn more_bytes_than_were_sent_is_an_error_and_is_not_retried() {
        let mut requests = 0;
        let outcome = sent_pieces(
            b"ab",
            16,
            |_, _| {
                requests += 1;
                Ok(3)
            },
            |_| panic!("waited"),
        );
        assert!(matches!(outcome, Err(Error::Invalid(_))));
        assert_eq!(requests, 1);
    }

    #[test]
    fn a_refusal_ends_the_input_at_once() {
        let refusals: [fn() -> Error; 2] =
            [|| refused(ErrorKind::NotFound), || Error::Invalid("bad")];
        for make in refusals {
            let mut requests = 0;
            let outcome = sent_pieces(
                b"ab",
                16,
                |_, _| {
                    requests += 1;
                    Err(make())
                },
                |_| panic!("waited"),
            );
            assert!(outcome.is_err());
            assert_eq!(requests, 1);
        }
    }

    /// Every piece each pane was given with its idempotency key, and what was told.
    #[derive(Default)]
    struct Log {
        delivered: Mutex<Vec<(String, Vec<u8>, String)>>,
        told: Mutex<Vec<String>>,
    }

    impl Log {
        fn to(&self, pane: &str) -> Vec<Vec<u8>> {
            self.each(pane, |bytes, _| bytes.clone())
        }

        fn keys_to(&self, pane: &str) -> Vec<String> {
            self.each(pane, |_, key| key.clone())
        }

        fn each<T>(&self, pane: &str, part: impl Fn(&Vec<u8>, &String) -> T) -> Vec<T> {
            let delivered = self.delivered.lock().unwrap();
            delivered
                .iter()
                .filter(|(to, _, _)| to == pane)
                .map(|(_, bytes, key)| part(bytes, key))
                .collect()
        }
    }

    /// Inputs that give each piece to `answer` after logging it. A short schedule, so a stall
    /// takes a moment.
    fn inputs(
        log: &Arc<Log>,
        answer: impl Fn(&str, &[u8]) -> Result<usize> + Send + Sync + 'static,
        connected: impl Fn() -> bool + Send + Sync + 'static,
        schedule: Schedule,
        told: mpsc::Sender<String>,
    ) -> PaneInputs {
        let (for_deliver, for_tell) = (Arc::clone(log), Arc::clone(log));
        PaneInputs::with_schedule(
            move |request| {
                let (pane, piece, key) = unpack(request);
                for_deliver.delivered.lock().unwrap().push((
                    pane.to_owned(),
                    piece.clone(),
                    key.to_owned(),
                ));
                answer(pane, &piece)
            },
            connected,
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
            || true,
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
            reconnect_wait: Duration::from_millis(12),
            reconnect_poll: Duration::from_millis(2),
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

    fn reconnect_rig(
        reconnect_wait: Duration,
        connected: impl Fn() -> bool + Send + Sync + 'static,
        answer: impl Fn(&str, &[u8]) -> Result<usize> + Send + Sync + 'static,
    ) -> (Arc<Log>, PaneInputs, mpsc::Receiver<String>) {
        let log = Arc::new(Log::default());
        let (told, heard) = mpsc::channel();
        let mut schedule = millis_schedule(10, 10, 100);
        schedule.reconnect_wait = reconnect_wait;
        let inputs = inputs(&log, answer, connected, schedule, told);
        (log, inputs, heard)
    }

    /// Sends `text` to a pane that has had nothing, and returns once it is on its way.
    fn first_leaves(inputs: &mut PaneInputs, log: &Log, text: &[u8]) {
        inputs.send("pane", text.to_vec()).unwrap();
        assert!(within(Duration::from_secs(2), || log.to("pane").len() == 1));
    }

    #[test]
    fn a_lost_reply_is_retried_with_the_same_key_and_keeps_order() {
        let connected = Arc::new(AtomicBool::new(false));
        let calls = AtomicUsize::new(0);
        let flag = Arc::clone(&connected);
        let (log, mut inputs, heard) = reconnect_rig(
            Duration::from_secs(5),
            move || flag.load(Ordering::SeqCst),
            move |_, piece| {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    return Err(Error::Timeout("pane.input".into()));
                }
                Ok(piece.len())
            },
        );
        first_leaves(&mut inputs, &log, b"first");
        inputs.send("pane", b"second".to_vec()).unwrap();
        connected.store(true, Ordering::SeqCst);
        assert!(within(Duration::from_secs(2), || log.to("pane").len() == 3));
        assert_eq!(
            log.to("pane"),
            [b"first".to_vec(), b"first".to_vec(), b"second".to_vec()]
        );
        let keys = log.keys_to("pane");
        assert_eq!(keys[0], keys[1]);
        assert_ne!(keys[1], keys[2]);
        assert!(heard.try_recv().is_err());
    }

    /// Three sends while the connection is there, and one when it does not come back.
    #[test]
    fn input_that_cannot_be_sent_drops_the_pane_queue_and_tells_once() {
        for (back, sends) in [(true, SEND_ATTEMPTS), (false, 1)] {
            let (release, gate) = mpsc::channel::<()>();
            let gate = Mutex::new(gate);
            let (log, mut inputs, heard) = reconnect_rig(
                Duration::from_millis(4),
                move || back,
                move |_, _| {
                    // Ends when the test lets go, with all three inputs queued.
                    let _ = gate.lock().unwrap().recv();
                    Err(Error::Disconnected)
                },
            );
            first_leaves(&mut inputs, &log, b"first");
            inputs.send("pane", b"second".to_vec()).unwrap();
            inputs.send("pane", b"third".to_vec()).unwrap();
            drop(release);
            assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
            assert!(heard.recv_timeout(Duration::from_millis(50)).is_err());
            assert_eq!(log.to("pane"), vec![b"first".to_vec(); sends]);
            let keys: HashSet<String> = log.keys_to("pane").into_iter().collect();
            assert_eq!(keys.len(), 1);
        }
    }

    #[test]
    fn closing_a_pane_while_waiting_for_the_connection_ends_without_a_word() {
        let (log, mut inputs, heard) = reconnect_rig(
            Duration::from_secs(60),
            || false,
            |_, _| Err(Error::Disconnected),
        );
        first_leaves(&mut inputs, &log, b"waiting");
        let closing = Instant::now();
        inputs.close("pane");
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(log.to("pane").len(), 1);
        assert!(heard.try_recv().is_err());
        assert!(closing.elapsed() < Duration::from_secs(1));
    }
}
