use soyeht_protocol::{frame::Frame, limits};
use std::sync::OnceLock;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
};
use tokio::sync::{Notify, mpsc, oneshot};

struct Budget {
    used: AtomicUsize,
    close_reason: AtomicU8,
    /// A close that waits for the answer of one method's request: the connection closes after the
    /// answer to that method is written and not before (`Outbox::close_after_answer`). The method
    /// is there so that the answer of another request, one that runs at the same time, does not
    /// take it.
    close_after_answer: Mutex<Option<(CloseReason, &'static str)>>,
    /// Such a close was asked for; it stays set once the answer has gone out.
    close_asked: AtomicBool,
    wake: Notify,
    /// What a replay waits for: the level the queue must fall to, `NOT_WAITING` when none does.
    /// See [`Outbox::has_room_or_wake`].
    room: AtomicUsize,
    room_waker: OnceLock<Arc<Notify>>,
}

const NOT_WAITING: usize = usize::MAX;

impl Budget {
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
    current: Option<Arc<AtomicBool>>,
    /// The connection closes with this reason once the frame is written.
    close_after_write: Option<CloseReason>,
}
impl Packet {
    pub fn is_current(&self) -> bool {
        self.current
            .as_ref()
            .is_none_or(|flag| flag.load(Ordering::Acquire))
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
    control: mpsc::UnboundedSender<Packet>,
    terminal: mpsc::UnboundedSender<Packet>,
}
pub struct Receiver {
    reported_close: bool,
    budget: Arc<Budget>,
    control: mpsc::UnboundedReceiver<Packet>,
    terminal: mpsc::UnboundedReceiver<Packet>,
}

pub fn channel() -> (Outbox, Receiver) {
    let budget = Arc::new(Budget {
        used: AtomicUsize::new(0),
        close_reason: AtomicU8::new(0),
        close_after_answer: Mutex::new(None),
        close_asked: AtomicBool::new(false),
        wake: Notify::new(),
        room: AtomicUsize::new(NOT_WAITING),
        room_waker: OnceLock::new(),
    });
    let (control, control_rx) = mpsc::unbounded_channel();
    let (terminal, terminal_rx) = mpsc::unbounded_channel();
    (
        Outbox {
            budget: Arc::clone(&budget),
            page_lock: Arc::new(tokio::sync::Mutex::new(())),
            control,
            terminal,
        },
        Receiver {
            reported_close: false,
            budget,
            control: control_rx,
            terminal: terminal_rx,
        },
    )
}

impl Outbox {
    pub fn close(&self, reason: CloseReason) {
        // ignored: the first close reason wins; a later one is deliberately ignored.
        let _ = self.budget.close_reason.compare_exchange(
            0,
            reason as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        self.budget.wake.notify_one();
    }
    /// Closes the connection with `reason` right after the answer to a request of `method` is
    /// written, so the one who asked reads the answer before the close. The answer functions
    /// ([`Outbox::send_answer`] and the others that take a method) take it, and only for that
    /// method: another request's answer, written first, leaves it armed. A close that cannot wait
    /// for an answer is [`Outbox::close`].
    pub fn close_after_answer(&self, reason: CloseReason, method: &'static str) {
        self.budget.close_asked.store(true, Ordering::Release);
        *self
            .budget
            .close_after_answer
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((reason, method));
    }

    /// The close that waits for the answer to `method`, taken: it closes after that answer only.
    fn take_close_for(&self, method: &str) -> Option<CloseReason> {
        let mut armed = self
            .budget
            .close_after_answer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *armed {
            Some((reason, waits_for)) if waits_for == method => {
                *armed = None;
                Some(reason)
            }
            _ => None,
        }
    }

    /// The bytes waiting for the writer.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.budget.used.load(Ordering::Acquire)
    }
    pub fn is_closed(&self) -> bool {
        self.close_reason().is_some()
    }
    /// Whether the connection is closed, or closes after an answer it still waits for: from then
    /// on it asks for nothing more, however long its writer takes to end.
    pub fn is_closing(&self) -> bool {
        self.is_closed() || self.budget.close_asked.load(Ordering::Acquire)
    }
    pub fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::from_byte(self.budget.close_reason.load(Ordering::Acquire))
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

    pub fn send(&self, frame: Frame) -> bool {
        let control = matches!(frame, Frame::Json(_));
        self.enqueue(frame, control)
    }

    /// The answer of a request of `method`: like [`Outbox::send`], and the last frame of the
    /// connection when a close waits for the answer to that method (`close_after_answer`).
    pub fn send_answer(&self, frame: Frame, method: &str) -> bool {
        let closes = self.take_close_for(method);
        self.enqueue_with_current(frame, true, None, closes)
    }

    /// [`Outbox::send_answer`] for the answer that follows the bytes of an attachment in the
    /// terminal queue.
    pub fn send_ordered_answer(&self, frame: Frame, method: &str) -> bool {
        let closes = self.take_close_for(method);
        self.enqueue_with_current(frame, false, None, closes)
    }

    /// Replay completion must follow its bytes in the terminal queue.
    pub fn send_ordered(&self, frame: Frame) -> bool {
        self.enqueue(frame, false)
    }

    pub fn send_stream(&self, frame: Frame, current: Arc<AtomicBool>) -> bool {
        self.enqueue_with_current(frame, false, Some(current), None)
    }

    fn enqueue(&self, frame: Frame, control: bool) -> bool {
        self.enqueue_with_current(frame, control, None, None)
    }

    fn enqueue_with_current(
        &self,
        frame: Frame,
        control: bool,
        current: Option<Arc<AtomicBool>>,
        close_after_write: Option<CloseReason>,
    ) -> bool {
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
        let packet = Packet {
            current,
            frame,
            _permit: Some(Permit {
                budget: Arc::clone(&self.budget),
                size,
            }),
            sent: None,
            close_after_write,
        };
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
    /// only after the writer confirms that the page reached the transport.
    pub async fn write_page(&self, frame: Frame) -> crate::errors::Result<()> {
        let _serial = self.page_lock.lock().await;
        if self.is_closed() {
            return Err(crate::errors::Error::ConnectionClosed);
        }
        let (sent, written) = oneshot::channel();
        self.control
            .send(Packet {
                current: None,
                frame,
                _permit: None,
                sent: Some(sent),
                close_after_write: None,
            })
            .map_err(|_| crate::errors::Error::ConnectionClosed)?;
        written
            .await
            .map_err(|_| crate::errors::Error::ConnectionClosed)
    }
}

impl Receiver {
    pub fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::from_byte(self.budget.close_reason.load(Ordering::Acquire))
    }

    pub async fn closed(&self) -> CloseReason {
        loop {
            let notified = self.budget.wake.notified();
            if let Some(reason) = self.close_reason() {
                return reason;
            }
            notified.await;
        }
    }

    fn closing_packet(&mut self) -> crate::errors::Result<Option<Packet>> {
        // Free queued bytes and wake blocked snapshot writers before the final error.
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
            current: None,
            close_after_write: Some(CloseReason::SlowConsumer),
        }))
    }

    pub async fn next(&mut self) -> crate::errors::Result<Option<Packet>> {
        if self.close_reason().is_some() {
            return self.closing_packet();
        }
        tokio::select! {
            biased;
            _ = self.budget.wake.notified() => self.closing_packet(),
            Some(packet) = self.control.recv() => Ok(Some(packet)),
            Some(packet) = self.terminal.recv() => Ok(Some(packet)),
            else => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::method;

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
        assert!(!outbox.is_closing());
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert!(!outbox.is_closed() && outbox.is_closing());
        // The answer of a request that ran at the same time and finished first is not the one the
        // close waits for.
        assert!(outbox.send_answer(Frame::Json(b"{}".to_vec()), method::STATE_SNAPSHOT));
        assert!(outbox.send_answer(Frame::Json(b"{}".to_vec()), method::DEVICE_REVOKE));
        assert!(outbox.send_answer(Frame::Json(b"{}".to_vec()), method::DEVICE_REVOKE));
        let other = receiver.next().await.unwrap().unwrap();
        assert_eq!(other.closes_connection(), None);
        let first = receiver.next().await.unwrap().unwrap();
        assert_eq!(first.closes_connection(), Some(CloseReason::DeviceRevoked));
        let second = receiver.next().await.unwrap().unwrap();
        assert_eq!(second.closes_connection(), None);
        // The answer has gone out, and its close is still the writer's to make.
        assert!(!outbox.is_closed() && outbox.is_closing());
    }

    #[tokio::test]
    async fn an_answer_that_follows_an_attachment_takes_the_close_too() {
        let (outbox, mut receiver) = channel();
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        assert!(outbox.send_ordered_answer(Frame::Json(b"{}".to_vec()), method::DEVICE_REVOKE));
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
        let task =
            tokio::spawn(async move { writing.write_page(Frame::Json(b"{}".to_vec())).await });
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
