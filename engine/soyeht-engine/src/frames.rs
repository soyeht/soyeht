//! Reading and writing one connection's frames.

use crate::{
    core_lock::{self, Shared},
    errors,
    outbox::{self, CloseReason},
    transport::{self, Incoming},
};
use soyeht_platform::log;
use soyeht_protocol::{frame::Frame, limits, method, method_family};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::time::Instant;

/// Pre-hello handshake deadline from connection start (contract 08 section 2.1).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// When a remote connection is asked for a sign of life. No sooner than each 30 s, for the battery
/// of a phone. The answer waits behind what the system still holds of ours, a few megabytes on a
/// slow link, so it has a whole minute.
pub(crate) const REMOTE_KEEPALIVE: Keepalive = Keepalive {
    idle: Duration::from_secs(30),
    pong: Duration::from_secs(60),
};

#[derive(Clone, Copy)]
pub(crate) struct Keepalive {
    pub(crate) idle: Duration,
    pub(crate) pong: Duration,
}

/// What the reader of a remote WebSocket tells its writer: how many frames arrived, of any kind.
/// Only what arrives counts. What we write proves nothing: a socket whose other side is gone takes
/// our bytes until its buffer is full.
pub(crate) struct Liveness {
    inbound: AtomicU64,
    /// Whether anybody reads. While a request is answered in turn, a pong would lie unread.
    reading: AtomicBool,
    timing: Keepalive,
}

impl Liveness {
    pub(crate) fn new(timing: Keepalive) -> Arc<Self> {
        Arc::new(Self {
            inbound: AtomicU64::new(0),
            reading: AtomicBool::new(false),
            timing,
        })
    }

    fn note_inbound(&self) {
        self.inbound.fetch_add(1, Ordering::Relaxed);
    }

    /// The reader starts or stops waiting for the other side. The time it did not listen does not
    /// count against it.
    fn reads(&self, reading: bool) {
        self.note_inbound();
        self.reading.store(reading, Ordering::Relaxed);
    }

    fn inbound(&self) -> u64 {
        self.inbound.load(Ordering::Relaxed)
    }
}

/// What the reader of one connection knows of it.
pub(crate) struct Reading<'a> {
    /// It never reverts, so a signed-in client's frames take no Core lock.
    authenticated: bool,
    started: Instant,
    liveness: Option<&'a Liveness>,
}

impl<'a> Reading<'a> {
    pub(crate) fn new(liveness: Option<&'a Liveness>) -> Self {
        Self {
            authenticated: false,
            started: Instant::now(),
            liveness,
        }
    }

    /// Whether a refusal of `method` ends the connection: before `hello`, everything but the
    /// pairing (contract 08, section 2.1), and `hello` itself always.
    pub(crate) fn ends_when_refused(&self, method: &str) -> bool {
        method == method::HELLO || !self.authenticated && !method_family::PAIR.contains(&method)
    }

    /// Reads the next frame. Until the handshake completes it is bounded by one deadline, counted
    /// from the start of the connection.
    pub(crate) async fn next_frame(
        &mut self,
        core: &Shared,
        id: &str,
        reader: &mut transport::Reader,
    ) -> Result<Frame, CloseReason> {
        let deadline = self.handshake_deadline(core, id).await?;
        if let Some(liveness) = self.liveness {
            liveness.reads(true);
        }
        loop {
            let read = if let Some(by) = deadline {
                tokio::time::timeout_at(by, reader.next_incoming())
                    .await
                    .map_err(|_| CloseReason::HandshakeTimeout)?
            } else {
                reader.next_incoming().await
            };
            match read {
                Ok(Some(Incoming::Frame(frame))) => {
                    if let Some(liveness) = self.liveness {
                        liveness.reads(false);
                    }
                    return Ok(frame);
                }
                Ok(Some(Incoming::Alive)) => {
                    if let Some(liveness) = self.liveness {
                        liveness.note_inbound();
                    }
                }
                Ok(None) => return Err(CloseReason::PeerClosed),
                // ignored: `ReadError` is the reason the close record logs; the transport's text can carry addresses.
                Err(_) => return Err(CloseReason::ReadError),
            }
        }
    }

    /// When a connection that has not said `hello` ends; `None` once it has.
    async fn handshake_deadline(
        &mut self,
        core: &Shared,
        id: &str,
    ) -> Result<Option<Instant>, CloseReason> {
        if self.authenticated {
            return Ok(None);
        }
        let wait = handshake_wait(core, id.to_owned()).await?;
        self.authenticated = wait.is_none();
        Ok(wait.map(|wait| self.started + wait))
    }
}

async fn handshake_wait(
    core: &Shared,
    connection: String,
) -> Result<Option<Duration>, CloseReason> {
    core_lock::with(core, "read_wait", move |core| {
        let client = core
            .clients
            .get(&connection)
            .ok_or_else(|| errors::internal("Connection disappeared"))?;
        Ok(if client.actor.is_some() {
            None
        } else if client.pair_request.is_some() {
            Some(Duration::from_secs(limits::PAIRING_WINDOW_SECONDS as u64))
        } else {
            Some(HANDSHAKE_TIMEOUT)
        })
    })
    .await
    .map_err(|_| CloseReason::WorkerFailed)
}

/// The writer's side of [`Liveness`].
struct Watch {
    liveness: Arc<Liveness>,
    seen: u64,
    /// A ping was sent and nothing has arrived since.
    asked: bool,
    due: Instant,
}

impl Watch {
    fn new(liveness: Arc<Liveness>) -> Self {
        Self {
            seen: liveness.inbound(),
            asked: false,
            due: Instant::now() + liveness.timing.idle,
            liveness,
        }
    }

    /// What to do when `due` has come: ask, wait on, or end the connection.
    async fn check(
        &mut self,
        receiver: &outbox::Receiver,
        writer: &mut transport::Writer,
    ) -> Result<(), CloseReason> {
        let timing = self.liveness.timing;
        let inbound = self.liveness.inbound();
        if inbound != self.seen || !self.liveness.reading.load(Ordering::Relaxed) {
            self.seen = inbound;
            self.asked = false;
            self.due = Instant::now() + timing.idle;
            return Ok(());
        }
        if self.asked {
            return Err(CloseReason::KeepaliveTimeout);
        }
        self.asked = true;
        self.due = Instant::now() + timing.pong;
        tokio::select! {
            sent = tokio::time::timeout_at(self.due, writer.ping()) => match sent {
                Ok(Ok(())) => Ok(()),
                // ignored: the close reason is the record: it is logged when the connection closes.
                Ok(Err(_)) => Err(CloseReason::WriteError),
                Err(_elapsed) => Err(CloseReason::KeepaliveTimeout),
            },
            reason = receiver.closed() => Err(reason),
        }
    }
}

/// Waits for the next packet to write, and looks after a silent remote connection meanwhile.
async fn next_packet(
    receiver: &mut outbox::Receiver,
    writer: &mut transport::Writer,
    watch: &mut Option<Watch>,
) -> Result<Option<outbox::Packet>, CloseReason> {
    let Some(watch) = watch else {
        return read_outbox(receiver).await;
    };
    loop {
        tokio::select! {
            biased;
            // First, so that a terminal that never stops writing does not put the question off.
            () = tokio::time::sleep_until(watch.due) => watch.check(receiver, writer).await?,
            packet = read_outbox(receiver) => return packet,
        }
    }
}

/// Ends when one frame to a remote connection has stood in its write for longer than a healthy one
/// takes on the slowest link: at most a megabyte, and the watch does not run meanwhile.
async fn stood_still(watch: Option<&Watch>) {
    match watch.map(|watch| watch.liveness.timing) {
        Some(timing) => tokio::time::sleep(timing.idle + timing.pong).await,
        None => std::future::pending().await,
    }
}

async fn read_outbox(
    receiver: &mut outbox::Receiver,
) -> Result<Option<outbox::Packet>, CloseReason> {
    match receiver.next().await {
        Ok(packet) => Ok(packet),
        Err(error) => {
            log::failure("engine.connection_writer_failed", &error);
            Err(CloseReason::WorkerFailed)
        }
    }
}

/// Writes what the connection is sent until it closes, and says why it did. A remote connection
/// brings its `liveness`; a local one ends with its program and is never asked.
pub(crate) async fn write_frames(
    mut receiver: outbox::Receiver,
    mut writer: transport::Writer,
    liveness: Option<Arc<Liveness>>,
) -> CloseReason {
    let mut watch = liveness.map(Watch::new);
    let reason = loop {
        let mut packet = match next_packet(&mut receiver, &mut writer, &mut watch).await {
            Ok(Some(packet)) => packet,
            Ok(None) => {
                break receiver
                    .close_reason()
                    .unwrap_or(CloseReason::WriterStopped);
            }
            Err(reason) => break reason,
        };
        if !packet.is_current() {
            continue;
        }
        if let Some(reason) = packet.closes_connection() {
            if matches!(
                tokio::time::timeout_at(receiver.last_frame_by(), writer.write(&packet.frame))
                    .await,
                Ok(Ok(()))
            ) {
                receiver.last_frame_written();
            }
            break reason;
        }
        let result = tokio::select! {
            result = writer.write(&packet.frame) => result,
            reason = receiver.closed() => {
                break reason;
            }
            () = stood_still(watch.as_ref()) => break CloseReason::KeepaliveTimeout,
        };
        match result {
            Ok(()) => packet.written(),
            // ignored: the close reason is the record: it is logged when the connection closes.
            Err(_) => break CloseReason::WriteError,
        }
    };
    // ignored: bounded best effort; the reason below already says why the connection ended.
    let _ = tokio::time::timeout(outbox::CLOSE_WRITER, writer.close()).await;
    reason
}

#[cfg(test)]
mod tests;
