mod unanswered;

use crate::commit_marks::{Mark, Marks, Wait};
use soyeht_protocol::{frame::Frame, limits};
use std::collections::VecDeque;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};
use unanswered::Unanswered;

/// How long the last frame of a connection may take to be written, counted for a close that waits
/// for an answer from the moment it was asked for ([`Outbox::close_after_answer`]).
pub(crate) const LAST_FRAME: Duration = Duration::from_secs(5);
/// How long the writer may then take to close its side.
pub(crate) const CLOSE_WRITER: Duration = Duration::from_secs(1);
/// How long the reader goes on after the last answer was written, throwing away what arrives.
pub(crate) const READ_ON: Duration = Duration::from_secs(1);

struct Budget {
    used: AtomicUsize,
    close_reason: AtomicU8,
    /// Set once, by the first close that waits for an answer, and never taken back.
    last_answer: OnceLock<LastAnswer>,
    wake: Notify,
    /// What a replay waits for: the level the queue must fall to, `NOT_WAITING` when none does.
    /// See [`Outbox::has_room_or_wake`].
    room: AtomicUsize,
    room_waker: OnceLock<Arc<Notify>>,
}

const NOT_WAITING: usize = usize::MAX;

/// The answer after which a connection closes, the only frame it is still sent
/// ([`Outbox::close_after_answer`]).
struct LastAnswer {
    reason: CloseReason,
    /// The method answered, so that the answer of another request, one that runs at the same
    /// time, does not pass for it.
    method: &'static str,
    /// Written by then or not at all.
    by: Instant,
    queued: AtomicBool,
    written: AtomicBool,
}

impl Budget {
    fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::from_byte(self.close_reason.load(Ordering::Acquire))
    }

    fn end(&self, reason: CloseReason) {
        // ignored: the first close reason wins; a later one is deliberately ignored.
        let _ = self.close_reason.compare_exchange(
            0,
            reason as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        self.wake.notify_one();
    }

    /// The reason the connection ends now: it was closed, or the time of its last answer is over.
    async fn ended(&self) -> CloseReason {
        loop {
            let notified = self.wake.notified();
            if let Some(reason) = self.close_reason() {
                return reason;
            }
            match self.last_answer.get() {
                None => notified.await,
                Some(last) => {
                    if tokio::time::timeout_at(last.by, notified).await.is_err() {
                        self.end(last.reason);
                    }
                }
            }
        }
    }

    /// Raises the waker of a replay that waits for the queue to fall to `level`, once it has.
    ///
    /// The feeder stores `room` and then reads `used`; the writer lowers `used` and then reads
    /// `room`. Each side must see the other's write or the other side's read, which a store
    /// followed by a load only guarantees when both are `SeqCst`: with weaker orderings both
    /// can read the old value and the wake is lost until the tick's next deadline.
    fn wake_if_room(&self, used: usize) {
        let level = self.room.load(Ordering::SeqCst);
        if level != NOT_WAITING
            && used <= level
            && self
                .room
                .compare_exchange(level, NOT_WAITING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            && let Some(waker) = self.room_waker.get()
        {
            waker.notify_one();
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CloseReason {
    ServerShutdown = 1,
    PeerClosed = 2,
    ReadError = 3,
    InvalidFrame = 4,
    InvalidJson = 5,
    HandshakeTimeout = 6,
    HandshakeRejected = 7,
    WorkerFailed = 8,
    SnapshotWriteFailed = 9,
    WriteError = 10,
    SlowConsumer = 11,
    DeviceRevoked = 12,
    StreamChanged = 13,
    WriterStopped = 14,
    RoleChanged = 15,
    KeepaliveTimeout = 16,
}

impl CloseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ServerShutdown => "server_shutdown",
            Self::PeerClosed => "peer_closed",
            Self::ReadError => "read_error",
            Self::InvalidFrame => "invalid_frame",
            Self::InvalidJson => "invalid_json",
            Self::HandshakeTimeout => "handshake_timeout",
            Self::HandshakeRejected => "handshake_rejected",
            Self::WorkerFailed => "worker_failed",
            Self::SnapshotWriteFailed => "snapshot_write_failed",
            Self::WriteError => "write_error",
            Self::SlowConsumer => "slow_consumer",
            Self::DeviceRevoked => "device_revoked",
            Self::StreamChanged => "stream_changed",
            Self::WriterStopped => "writer_stopped",
            Self::RoleChanged => "role_changed",
            Self::KeepaliveTimeout => "keepalive_timeout",
        }
    }

    fn from_byte(value: u8) -> Option<Self> {
        Some(match value {
            1 => Self::ServerShutdown,
            2 => Self::PeerClosed,
            3 => Self::ReadError,
            4 => Self::InvalidFrame,
            5 => Self::InvalidJson,
            6 => Self::HandshakeTimeout,
            7 => Self::HandshakeRejected,
            8 => Self::WorkerFailed,
            9 => Self::SnapshotWriteFailed,
            10 => Self::WriteError,
            11 => Self::SlowConsumer,
            12 => Self::DeviceRevoked,
            13 => Self::StreamChanged,
            14 => Self::WriterStopped,
            15 => Self::RoleChanged,
            16 => Self::KeepaliveTimeout,
            _ => return None,
        })
    }
}
struct Permit {
    budget: Arc<Budget>,
    size: usize,
}
impl Drop for Permit {
    fn drop(&mut self) {
        // `SeqCst`: see `Budget::wake_if_room`.
        let before = self.budget.used.fetch_sub(self.size, Ordering::SeqCst);
        self.budget.wake_if_room(before.saturating_sub(self.size));
    }
}

pub struct Packet {
    pub frame: Frame,
    _permit: Option<Permit>,
    sent: Option<oneshot::Sender<()>>,
    /// The commits this frame tells of: it is not written before they are durable.
    wait: Wait,
    current: Option<Arc<AtomicBool>>,
    /// The connection closes with this reason once the frame is written.
    close_after_write: Option<CloseReason>,
    /// The stream this frame is the answer of: its frames are written after it.
    answers: Option<Arc<AtomicBool>>,
}
impl Packet {
    pub fn is_current(&self) -> bool {
        self.current
            .as_ref()
            .is_none_or(|flag| flag.load(Ordering::Acquire))
    }
    fn is_of(&self, stream: &Arc<AtomicBool>) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, stream))
    }
    pub fn written(&mut self) {
        if let Some(sent) = self.sent.take() {
            // ignored: the waiter may have given up; nobody is left to tell then.
            let _ = sent.send(());
        }
    }
    pub fn closes_connection(&self) -> Option<CloseReason> {
        self.close_after_write
    }
}

#[derive(Clone)]
pub struct Outbox {
    budget: Arc<Budget>,
    page_lock: Arc<tokio::sync::Mutex<()>>,
    marks: Marks,
    unanswered: Unanswered,
    control: mpsc::UnboundedSender<Packet>,
    terminal: mpsc::UnboundedSender<Packet>,
}
pub struct Receiver {
    reported_close: bool,
    budget: Arc<Budget>,
    marks: Marks,
    unanswered: Unanswered,
    /// The first control frame, while it waits for its commits. Those behind it stay in their queue.
    held: Option<Packet>,
    /// What waits of the queue of the terminals, whose other frames pass it: answers that wait for
    /// their commits, and the frames of a stream whose answer was not written yet.
    held_answers: VecDeque<Packet>,
    control: mpsc::UnboundedReceiver<Packet>,
    terminal: mpsc::UnboundedReceiver<Packet>,
}

/// A queue of its own, where nothing waits for a commit.
#[cfg(test)]
pub fn channel() -> (Outbox, Receiver) {
    channel_of(Marks::of_a_new_engine())
}

/// The queue of a connection to the engine whose commits `marks` counts.
pub fn channel_of(marks: Marks) -> (Outbox, Receiver) {
    let budget = Arc::new(Budget {
        used: AtomicUsize::new(0),
        close_reason: AtomicU8::new(0),
        last_answer: OnceLock::new(),
        wake: Notify::new(),
        room: AtomicUsize::new(NOT_WAITING),
        room_waker: OnceLock::new(),
    });
    let unanswered = Unanswered::default();
    let (control, control_rx) = mpsc::unbounded_channel();
    let (terminal, terminal_rx) = mpsc::unbounded_channel();
    (
        Outbox {
            budget: Arc::clone(&budget),
            page_lock: Arc::new(tokio::sync::Mutex::new(())),
            marks: marks.clone(),
            unanswered: unanswered.clone(),
            control,
            terminal,
        },
        Receiver {
            reported_close: false,
            budget,
            marks,
            unanswered,
            held: None,
            held_answers: VecDeque::new(),
            control: control_rx,
            terminal: terminal_rx,
        },
    )
}

impl Outbox {
    /// Closes the connection now. One that already closes after an answer
    /// ([`Outbox::close_after_answer`]) keeps to that: it is sent nothing else and has its own
    /// deadline, so a later close only could take the answer away. The reason of that later close
    /// is not kept either: [`Outbox::close_reason`] stays `None` until the deadline. This holds for
    /// `ServerShutdown` too, and does not delay the engine's exit, which waits for no connection.
    pub fn close(&self, reason: CloseReason) {
        if self.budget.last_answer.get().is_none() {
            self.budget.end(reason);
        }
    }
    /// Closes the connection with `reason` right after the answer to a request of `method` is
    /// written, so the one who asked reads the answer before the close. From here on the
    /// connection counts as closed ([`Outbox::is_closed`]) and that answer is the only frame it is
    /// sent: every other one is refused, and what was queued before is dropped unsent. The answer
    /// is written within `LAST_FRAME` or the connection closes without it. The answer functions
    /// ([`Outbox::send_answer`] and the others that take a method) know it by the method.
    pub fn close_after_answer(&self, reason: CloseReason, method: &'static str) {
        self.budget.last_answer.get_or_init(|| LastAnswer {
            reason,
            method,
            by: Instant::now() + LAST_FRAME,
            queued: AtomicBool::new(false),
            written: AtomicBool::new(false),
        });
        // A write that is under way learns its deadline.
        self.budget.wake.notify_one();
    }

    /// The close that waits for the answer to `method`, for the first such answer only.
    fn take_close_for(&self, method: &str) -> Option<CloseReason> {
        let last = self.budget.last_answer.get()?;
        (last.method == method && !last.queued.swap(true, Ordering::AcqRel)).then_some(last.reason)
    }

    /// The bytes waiting for the writer.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.budget.used.load(Ordering::Acquire)
    }
    /// Whether the connection is over for the engine: nothing is sent to it and nothing it sends is
    /// applied. It is so from the moment a close is asked for, also while the connection still
    /// waits for its last answer, however long its writer takes to end.
    pub fn is_closed(&self) -> bool {
        self.close_reason().is_some() || self.budget.last_answer.get().is_some()
    }
    pub fn close_reason(&self) -> Option<CloseReason> {
        self.budget.close_reason()
    }
    /// Whether the answer the connection closes after was written: not before it is, and never when
    /// its time was over or the write failed.
    pub fn has_answered_last(&self) -> bool {
        let last = self.budget.last_answer.get();
        last.is_some_and(|last| last.written.load(Ordering::Acquire))
    }

    /// Whether the queue would hold `level` bytes or fewer with `more` bytes in it.
    pub fn has_room_for(&self, more: usize, level: usize) -> bool {
        self.budget
            .used
            .load(Ordering::Acquire)
            .saturating_add(more)
            <= level
    }

    /// Whether the queue holds `level` bytes or fewer. When it holds more, `waker` is raised
    /// once, as soon as the writer has brought it down to `level`: a replay that stops short
    /// of a full queue is started again then, and nothing polls for it (ADR 0168).
    pub fn has_room_or_wake(&self, level: usize, waker: &Arc<Notify>) -> bool {
        if self.budget.used.load(Ordering::Acquire) <= level {
            return true;
        }
        self.budget.room_waker.get_or_init(|| Arc::clone(waker));
        // `SeqCst` on the store and the load after it: see `Budget::wake_if_room`.
        self.budget.room.store(level, Ordering::SeqCst);
        // The writer may have emptied the queue between the check and the store.
        self.budget
            .wake_if_room(self.budget.used.load(Ordering::SeqCst));
        false
    }

    /// Sends what the engine tells this connection, which waits for the commits made so far, or a
    /// terminal's bytes, which wait for none.
    pub fn send(&self, frame: Frame) -> bool {
        let control = matches!(frame, Frame::Json(_));
        let wait = if control {
            self.wait_for(self.marks.now())
        } else {
            Wait::NONE
        };
        self.enqueue(frame, control, wait, None, None, None)
    }

    /// What a frame told from a hold that ended with `mark` waits for.
    pub fn wait_for(&self, mark: Mark) -> Wait {
        self.marks.wait_for(mark)
    }

    /// The answer of a request of `method`, whose hold ended with `mark`: like [`Outbox::send`], and
    /// the last frame of the connection when a close waits for the answer to that method
    /// (`close_after_answer`).
    pub fn send_answer(&self, frame: Frame, method: &str, mark: Mark) -> bool {
        let closes = self.take_close_for(method);
        self.enqueue(frame, true, self.wait_for(mark), None, closes, None)
    }

    /// [`Outbox::send_answer`] for the answer that follows the bytes of an attachment in the
    /// terminal queue. All the parts have one `wait`, so they keep their order.
    pub fn send_ordered_answer(&self, frame: Frame, method: &str, wait: Wait) -> bool {
        let closes = self.take_close_for(method);
        self.enqueue(frame, false, wait, None, closes, None)
    }

    /// The bytes of an attachment, and an answer that follows them, in the terminal queue.
    pub fn send_ordered(&self, frame: Frame, wait: Wait) -> bool {
        self.enqueue(frame, false, wait, None, None, None)
    }

    /// The answer that names `stream`, sent before its first frame. It keeps its place among the
    /// answers, and only the frames of `stream` wait until it is written.
    pub fn send_stream_answer(&self, frame: Frame, stream: &Arc<AtomicBool>) -> bool {
        self.unanswered.add(stream);
        let wait = self.wait_for(self.marks.now());
        self.enqueue(frame, true, wait, None, None, Some(Arc::clone(stream)))
    }

    /// The bytes of a terminal and the notices between them, which wait for no commit.
    pub fn send_stream(&self, frame: Frame, current: Arc<AtomicBool>) -> bool {
        self.enqueue(frame, false, Wait::NONE, Some(current), None, None)
    }

    fn enqueue(
        &self,
        frame: Frame,
        control: bool,
        wait: Wait,
        current: Option<Arc<AtomicBool>>,
        close_after_write: Option<CloseReason>,
        answers: Option<Arc<AtomicBool>>,
    ) -> bool {
        let permit = if close_after_write.is_some() {
            None
        } else {
            if self.is_closed() {
                return false;
            }
            let size = match &frame {
                Frame::Json(bytes) => bytes.len() + 5,
                Frame::Terminal { bytes, .. } | Frame::Attachment { bytes, .. } => bytes.len() + 21,
            };
            if self
                .budget
                .used
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                    used.checked_add(size)
                        .filter(|sum| *sum <= limits::CONNECTION_QUEUE_BYTES)
                })
                .is_err()
            {
                self.close(CloseReason::SlowConsumer);
                return false;
            }
            Some(Permit {
                budget: Arc::clone(&self.budget),
                size,
            })
        };
        let packet = Packet {
            frame,
            _permit: permit,
            sent: None,
            wait,
            current,
            close_after_write,
            answers,
        };
        self.queue(control, packet)
    }

    /// Hands a frame to the writer. The last answer has no permit: a queue that is full of frames
    /// that will be dropped does not keep it out.
    fn queue(&self, control: bool, packet: Packet) -> bool {
        let sender = if control {
            &self.control
        } else {
            &self.terminal
        };
        if sender.send(packet).is_err() {
            self.close(CloseReason::WriterStopped);
            return false;
        }
        true
    }

    /// Snapshot pages bypass the live queue budget, one page at a time. Return
    /// only after the writer confirms that the page reached the transport. The page was made in a
    /// hold that ended with `mark`.
    pub async fn write_page(&self, frame: Frame, mark: Mark) -> crate::errors::Result<()> {
        let _serial = self.page_lock.lock().await;
        if self.is_closed() {
            return Err(crate::errors::Error::ConnectionClosed);
        }
        let (sent, written) = oneshot::channel();
        self.control
            .send(Packet {
                wait: self.wait_for(mark),
                current: None,
                frame,
                _permit: None,
                sent: Some(sent),
                close_after_write: None,
                answers: None,
            })
            .map_err(|_| crate::errors::Error::ConnectionClosed)?;
        written
            .await
            .map_err(|_| crate::errors::Error::ConnectionClosed)
    }
}

impl Receiver {
    pub fn close_reason(&self) -> Option<CloseReason> {
        self.budget.close_reason()
    }

    pub async fn closed(&self) -> CloseReason {
        self.budget.ended().await
    }

    /// When the frame that closes the connection must have been written.
    pub fn last_frame_by(&self) -> Instant {
        self.budget
            .last_answer
            .get()
            .map_or_else(|| Instant::now() + LAST_FRAME, |last| last.by)
    }

    /// The writer wrote the frame that closes the connection. It is the last answer unless a close
    /// reason is set already: then it is the error of a queue that overflowed.
    pub fn last_frame_written(&self) {
        if let Some(last) = self.budget.last_answer.get()
            && self.close_reason().is_none()
        {
            last.written.store(true, Ordering::Release);
        }
    }

    fn closing_packet(&mut self) -> crate::errors::Result<Option<Packet>> {
        // Free queued bytes and wake blocked snapshot writers before the final error.
        self.held = None;
        self.held_answers.clear();
        self.control.close();
        self.terminal.close();
        while self.control.try_recv().is_ok() {}
        while self.terminal.try_recv().is_ok() {}
        if self.reported_close || self.close_reason() != Some(CloseReason::SlowConsumer) {
            return Ok(None);
        }
        self.reported_close = true;
        Ok(Some(Packet {
            frame: crate::model::failure(
                serde_json::Value::Null,
                crate::errors::wire(crate::errors::slow_consumer(
                    "Output queue exceeded; request a new snapshot",
                )),
            )?,
            _permit: None,
            sent: None,
            // It tells of nothing that is stored.
            wait: Wait::NONE,
            current: None,
            close_after_write: Some(CloseReason::SlowConsumer),
            answers: None,
        }))
    }

    /// Whether `packet` belongs behind a frame of its stream that waits.
    fn follows_a_held_one(&self, packet: &Packet) -> bool {
        let mut held = self.held_answers.iter();
        held.any(|held| held.current.as_ref().is_some_and(|of| packet.is_of(of)))
    }

    pub async fn next(&mut self) -> crate::errors::Result<Option<Packet>> {
        loop {
            let wait_of = |held: Option<&Packet>| held.map_or(Wait::NONE, |held| held.wait);
            let control_wait = wait_of(self.held.as_ref());
            let answer = self.held_answers.front();
            let answer_wait = wait_of(answer);
            let answer_may_go = answer.is_some_and(|packet| !self.unanswered.holds(packet));
            let packet = tokio::select! {
                biased;
                _ = self.budget.ended() => return self.closing_packet(),
                () = self.marks.durable(control_wait), if self.held.is_some() => self.held.take(),
                () = self.marks.durable(answer_wait), if answer_may_go => {
                    self.held_answers.pop_front()
                }
                Some(packet) = self.control.recv(), if self.held.is_none() => {
                    if packet.wait.is_over() {
                        Some(packet)
                    } else {
                        self.held = Some(packet);
                        None
                    }
                }
                Some(packet) = self.terminal.recv() => {
                    if !packet.wait.is_over()
                        || self.unanswered.holds(&packet)
                        || self.follows_a_held_one(&packet)
                    {
                        self.held_answers.push_back(packet);
                        None
                    } else {
                        Some(packet)
                    }
                }
                else => return Ok(None),
            };
            if let Some(answered) = packet.as_ref().and_then(|packet| packet.answers.as_ref()) {
                self.unanswered.remove(answered);
            }
            // What was queued before a close that waits for its answer is dropped here, unsent.
            if let Some(packet) = packet
                && (packet.close_after_write.is_some() || self.budget.last_answer.get().is_none())
            {
                return Ok(Some(packet));
            }
        }
    }
}

#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::method;

    fn terminal(bytes: usize) -> Frame {
        Frame::Terminal {
            pane_ref: 1,
            generation: 1,
            offset: 0,
            bytes: vec![1; bytes],
        }
    }

    #[tokio::test]
    async fn replaced_stream_invalidates_queued_bytes_and_completion() {
        let (outbox, mut receiver) = channel();
        let current = Arc::new(AtomicBool::new(true));
        outbox.send_stream(
            Frame::Terminal {
                pane_ref: 1,
                generation: 1,
                offset: 0,
                bytes: b"old".to_vec(),
            },
            Arc::clone(&current),
        );
        outbox.send_stream(
            Frame::Json(b"{\"method\":\"stream.replay_done\"}".to_vec()),
            Arc::clone(&current),
        );
        current.store(false, Ordering::Release);
        assert!(!receiver.next().await.unwrap().unwrap().is_current());
        assert!(!receiver.next().await.unwrap().unwrap().is_current());
        assert_eq!(outbox.budget.used.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn the_answer_a_close_waits_for_is_the_last_frame_written_and_only_that_one() {
        let (outbox, mut receiver) = channel();
        let frame = |text: &str| Frame::Json(text.as_bytes().to_vec());
        // Queued before the close is asked for, on both queues, up to what the queue holds.
        assert!(outbox.send(frame("{}")));
        while outbox.budget.used.load(Ordering::Acquire) + 65557 <= limits::CONNECTION_QUEUE_BYTES {
            assert!(outbox.send(terminal(65536)));
        }
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert!(outbox.is_closed());
        // The answer of a request that ran at the same time is not the one the close waits for,
        // and a close asked for afterwards does not take that one away.
        assert!(!outbox.send_answer(frame("{}"), method::STATE_SNAPSHOT, Mark::NONE));
        assert!(!outbox.send(terminal(1)));
        assert!(outbox.write_page(frame("{}"), Mark::NONE).await.is_err());
        outbox.close(CloseReason::WorkerFailed);
        assert!(outbox.send_answer(frame("[1]"), method::DEVICE_REVOKE, Mark::NONE));
        assert!(!outbox.send_answer(frame("[2]"), method::DEVICE_REVOKE, Mark::NONE));
        let answer = receiver.next().await.unwrap().unwrap();
        assert_eq!(answer.closes_connection(), Some(CloseReason::DeviceRevoked));
        assert!(matches!(&answer.frame, Frame::Json(bytes) if bytes == b"[1]"));
        drop(receiver);
        assert_eq!(outbox.budget.used.load(Ordering::Acquire), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_close_that_waits_for_an_answer_that_never_comes_ends_at_its_deadline() {
        let (outbox, mut receiver) = channel();
        assert!(outbox.send(terminal(1)));
        let asked = Instant::now();
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert_eq!(receiver.last_frame_by(), asked + LAST_FRAME);
        // A frame whose writing had begun is given up then too.
        assert_eq!(receiver.closed().await, CloseReason::DeviceRevoked);
        assert_eq!(asked.elapsed().as_secs(), LAST_FRAME.as_secs());
        assert!(receiver.next().await.unwrap().is_none());
        assert_eq!(receiver.close_reason(), Some(CloseReason::DeviceRevoked));
    }

    #[tokio::test]
    async fn an_answer_that_follows_an_attachment_takes_the_close_too() {
        let (outbox, mut receiver) = channel();
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert!(outbox.send_ordered_answer(
            Frame::Json(b"{}".to_vec()),
            method::DEVICE_REVOKE,
            Wait::NONE
        ));
        let answer = receiver.next().await.unwrap().unwrap();
        assert_eq!(answer.closes_connection(), Some(CloseReason::DeviceRevoked));
    }

    #[tokio::test]
    async fn control_has_priority_and_queue_memory_is_bounded() {
        let (outbox, mut receiver) = channel();
        assert!(outbox.send(Frame::Terminal {
            pane_ref: 1,
            generation: 1,
            offset: 0,
            bytes: vec![1; 65536]
        }));
        assert!(outbox.send(Frame::Json(b"{}".to_vec())));
        assert!(matches!(
            receiver.next().await.unwrap().unwrap().frame,
            Frame::Json(_)
        ));
        while outbox.send(Frame::Terminal {
            pane_ref: 1,
            generation: 1,
            offset: 0,
            bytes: vec![1; 65536],
        }) {}
        assert!(outbox.is_closed());
        assert_eq!(outbox.close_reason(), Some(CloseReason::SlowConsumer));
        assert!(outbox.budget.used.load(Ordering::Acquire) <= limits::CONNECTION_QUEUE_BYTES);
        let Frame::Json(bytes) = receiver.next().await.unwrap().unwrap().frame else {
            panic!("missing close reason")
        };
        let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(error["id"], serde_json::Value::Null);
        assert_eq!(error["error"]["data"]["kind"], "slow_consumer");
        assert_eq!(
            error["error"]["code"],
            soyeht_protocol::error_code(&soyeht_protocol::ErrorKind::SlowConsumer)
        );
        assert!(receiver.next().await.unwrap().is_none());
        drop(receiver);
        assert_eq!(outbox.budget.used.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn first_close_reason_wins_and_wakes_the_writer() {
        let (outbox, receiver) = channel();
        outbox.close(CloseReason::StreamChanged);
        outbox.close(CloseReason::ServerShutdown);
        assert_eq!(receiver.closed().await, CloseReason::StreamChanged);
        assert_eq!(outbox.close_reason(), Some(CloseReason::StreamChanged));
    }

    #[tokio::test]
    async fn snapshot_waits_for_transport_completion_without_spending_live_budget() {
        let (outbox, mut receiver) = channel();
        let writing = outbox.clone();
        let task = tokio::spawn(async move {
            writing
                .write_page(Frame::Json(b"{}".to_vec()), Mark::NONE)
                .await
        });
        let mut packet = receiver.next().await.unwrap().unwrap();
        assert!(!task.is_finished());
        assert_eq!(outbox.budget.used.load(Ordering::Acquire), 0);
        packet.written();
        assert!(task.await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn a_replay_that_waits_for_room_is_woken_once_the_writer_has_made_it() {
        let (outbox, mut receiver) = channel();
        let waker = Arc::new(Notify::new());
        let frame = || Frame::Terminal {
            pane_ref: 1,
            generation: 1,
            offset: 0,
            bytes: vec![1; 1000],
        };
        assert!(outbox.has_room_or_wake(1500, &waker));
        assert!(outbox.send(frame()) && outbox.send(frame()));
        assert!(!outbox.has_room_or_wake(1500, &waker));
        let woken = |waker: &Arc<Notify>| {
            let waker = Arc::clone(waker);
            async move {
                tokio::time::timeout(std::time::Duration::from_millis(20), waker.notified())
                    .await
                    .is_ok()
            }
        };
        // One frame taken and written leaves 1021 bytes: below the level.
        drop(receiver.next().await.unwrap().unwrap());
        assert!(woken(&waker).await);
        // Nobody waits now: the next frame leaving does not raise it again.
        assert!(outbox.has_room_or_wake(1500, &waker));
        drop(receiver.next().await.unwrap().unwrap());
        assert!(!woken(&waker).await);
    }
}
