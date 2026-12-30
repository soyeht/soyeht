//! The bridge of the `ssh` route to a remote machine (contract 22, section 4.1): `soyeht connect`.
//!
//! A client on another computer starts `ssh`, which runs this on the machine of the engine. The
//! bridge connects to the engine's local endpoint as its own account and copies bytes both ways
//! between that connection and its standard streams. It parses no frame and holds no data beyond
//! the read it is copying, so the client speaks to the engine as if it were on the socket.
//!
//! Standard output carries one thing of the bridge's own, before the first byte of the engine: a
//! line feed, the greeting and a line feed. Every failure comes before that, as an exit status the
//! client reads (`contracts/vectors/ssh-route.json`) and one log line on standard error.

use soyeht_platform::{
    fs::{self, LockError},
    local::{Stream, connect, peer_is_same_user},
    log,
};
use soyeht_protocol::{
    client_policy::REMOTE_BRIDGE_GREETING,
    data_directory::START_LOCK,
    limits::{TERMINAL_HEADER_BYTES, TERMINAL_PAYLOAD_BYTES},
};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// The log event of a run that did not end well; its `kind` says how.
pub const FAILED_EVENT: &str = "cli.connect_failed";
/// One read of either side: the most one terminal frame holds, header and payload. A frame the
/// engine writes in one call is read whole and written whole, so it is not cut in two.
const COPY_BYTES: usize = TERMINAL_HEADER_BYTES + TERMINAL_PAYLOAD_BYTES;
/// How often a bridge that asked for a start looks at whether the engine answers.
const POLL: Duration = Duration::from_millis(100);

/// How a bridge ended. Everything but [`End::Ended`] comes before the greeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The connection ended, on either side, after the greeting.
    Ended,
    /// A failure the bridge does not name. Whatever failed wrote its own log line, with the kind
    /// of its error, so this one is the only line of the run.
    Failed,
    /// No engine answered and no start was asked for.
    NoEngine,
    /// The endpoint is there and refused this program.
    Refused,
    /// A start was asked for and the login services are not registered on this machine.
    NotRegistered,
    /// The services were asked to start and no engine answered in time.
    NotStarted,
}

impl End {
    /// The exit status of the command.
    pub fn status(self) -> i32 {
        match self {
            Self::Ended => 0,
            Self::Failed => 1,
            Self::NoEngine => 3,
            Self::Refused => 4,
            Self::NotRegistered => 5,
            Self::NotStarted => 6,
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Self::Ended => "ended",
            Self::Failed => "failed",
            Self::NoEngine => "no_engine",
            Self::Refused => "refused",
            Self::NotRegistered => "not_registered",
            Self::NotStarted => "not_started",
        }
    }
}

/// What became of asking the service manager to start the engine's login services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// The service manager was asked and took the request.
    Asked,
    /// The services are not registered on this machine.
    NotRegistered,
    /// The service manager refused, or could not be asked.
    Refused,
}

/// The login services of the engine, as `--start` uses them.
pub trait Services: Send + Sync {
    /// Asks the service manager to start them, and nothing else: the bridge starts no program of
    /// its own, so what starts inherits none of its streams. An implementation logs why a start
    /// was refused.
    fn start(&self) -> Started;
}

/// One run of the bridge.
pub struct Bridge<'a> {
    /// The engine's local endpoint.
    pub endpoint: &'a Path,
    /// The data directory, where the start lock is (ADR 0102).
    pub directory: &'a Path,
    /// The services to start when no engine answers; `None` starts nothing.
    pub services: Option<Arc<dyn Services>>,
    /// The bound of a start, all of it: the lock, the service manager and the endpoint coming up.
    pub wait: Duration,
}

/// What a failed connection to the engine's endpoint means for the bridge: no engine (`None`),
/// or an end. A listener that is there and does not answer yet (`TimedOut` or `WouldBlock`, which
/// is what a Windows endpoint that is still coming up does) is no engine yet to a bridge that
/// waits for one, and a failure to a bridge that does not.
fn classify(error: &io::Error, waiting: bool) -> Result<Option<Stream>, End> {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Ok(None),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock if waiting => Ok(None),
        io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData => Err(End::Refused),
        _ => {
            log::failure(FAILED_EVENT, error);
            Err(End::Failed)
        }
    }
}

/// A connection to the engine at `endpoint` that runs as this user, `None` when no engine answers
/// there, or the end that a connection the engine refused, or one that failed, gives the bridge.
/// The socket's mode and directory already keep another account out; the peer is checked as well,
/// so a socket that another account bound is never given the client's bytes.
fn attempt(endpoint: &Path, waiting: bool) -> Result<Option<Stream>, End> {
    let stream = match connect(endpoint) {
        Ok(stream) => stream,
        Err(error) => return classify(&error, waiting),
    };
    let same_user = peer_is_same_user(&stream);
    owned_by_this_user(stream, same_user)
}

/// `stream` when the kernel said its peer runs as this user; a peer that runs as another is a
/// refusal, and a kernel that could not say is a failure.
fn owned_by_this_user(stream: Stream, same_user: io::Result<bool>) -> Result<Option<Stream>, End> {
    match same_user {
        Ok(true) => Ok(Some(stream)),
        Ok(false) => Err(End::Refused),
        Err(error) => {
            log::failure(FAILED_EVENT, &error);
            Err(End::Failed)
        }
    }
}

impl Bridge<'_> {
    /// Runs the bridge between the engine and the two streams, and says how it ended.
    pub fn run(&self, input: impl Read + Send + 'static, output: impl Write) -> End {
        let end = match self.open() {
            Ok(stream) => carry(stream, input, output),
            Err(end) => end,
        };
        // A failure the bridge does not name has said its kind already.
        if !matches!(end, End::Ended | End::Failed) {
            log::event(FAILED_EVENT, &[("kind", end.kind())]);
        }
        end
    }

    /// A connection to the engine, started first when it is absent and a start was asked for.
    fn open(&self) -> Result<Stream, End> {
        if let Some(stream) = attempt(self.endpoint, self.services.is_some())? {
            return Ok(stream);
        }
        let Some(services) = &self.services else {
            return Err(End::NoEngine);
        };
        let deadline = Instant::now() + self.wait;
        // One program at a time decides to start an engine: a window on this machine takes the
        // same lock. While another holds it, the bridge waits and takes over if it lets go.
        let mut lock = None;
        loop {
            if lock.is_none() {
                match fs::lock_singleton(self.directory, START_LOCK) {
                    Ok(held) => {
                        lock = Some(held);
                        // The engine may have come up since the previous attempt.
                        if let Some(stream) = attempt(self.endpoint, true)? {
                            return Ok(stream);
                        }
                        match ask(Arc::clone(services), deadline) {
                            Started::Asked => {}
                            Started::NotRegistered => return Err(End::NotRegistered),
                            Started::Refused => return Err(End::NotStarted),
                        }
                    }
                    Err(LockError::Held) => {}
                    Err(LockError::Io(error)) => {
                        log::failure(FAILED_EVENT, &error);
                        return Err(End::Failed);
                    }
                }
            }
            if let Some(stream) = attempt(self.endpoint, true)? {
                return Ok(stream);
            }
            if Instant::now() >= deadline {
                return Err(End::NotStarted);
            }
            std::thread::sleep(POLL);
        }
    }
}

/// Asks the service manager to start the services, and waits for its answer no later than
/// `deadline`: a service manager that is still at it then is one that did not start them.
fn ask(services: Arc<dyn Services>, deadline: Instant) -> Started {
    let (answer, answered) = mpsc::channel();
    let asking = std::thread::Builder::new().spawn(move || {
        // ignored: past its bound the bridge has stopped waiting for this answer
        answer.send(services.start()).ok();
    });
    // A start that could not even be asked for is one the service manager refused: status 6 says so.
    if asking.is_err() {
        return Started::Refused;
    }
    answered
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .unwrap_or(Started::Refused)
}

/// Writes the greeting, then copies until either side ends. Everything that can fail to set the
/// copy up is done before the greeting, so a status other than 0 never follows it.
fn carry(stream: Stream, input: impl Read + Send + 'static, mut output: impl Write) -> End {
    let upstream = match stream.try_clone() {
        Ok(upstream) => upstream,
        Err(error) => {
            log::failure(FAILED_EVENT, &error);
            return End::Failed;
        }
    };
    let (go, gone) = mpsc::channel::<()>();
    let to_engine = std::thread::Builder::new().spawn(move || {
        // Held back until the greeting is out: the client's first bytes follow it.
        if gone.recv().is_err() {
            return;
        }
        copy(input, &upstream);
        // The client has gone, or the engine has: the other direction ends with this one.
        if let Err(error) = upstream.shutdown(Shutdown::Both)
            && error.kind() != io::ErrorKind::NotConnected
        {
            log::failure(FAILED_EVENT, &error);
        }
    });
    if let Err(error) = to_engine {
        log::failure(FAILED_EVENT, &error);
        return End::Failed;
    }
    let greeting = format!("\n{REMOTE_BRIDGE_GREETING}\n");
    if output
        .write_all(greeting.as_bytes())
        .and_then(|()| output.flush())
        .is_err()
    {
        // Nobody reads the other end any more: there is no route to end. Dropping `go` ends the
        // thread that was waiting for it.
        return End::Ended;
    }
    if go.send(()).is_err() {
        return End::Ended;
    }
    copy(&stream, output);
    End::Ended
}

/// Copies `from` to `to`, one read at a time, until `from` ends or either side fails. A failure is
/// an end like any other: the route is over, and the client reads that from the stream closing.
/// A read that failed says its kind on standard error first.
fn copy(mut from: impl Read, mut to: impl Write) {
    let mut buffer = vec![0_u8; COPY_BYTES];
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::failure(FAILED_EVENT, &error);
                return;
            }
        };
        let Some(bytes) = buffer.get(..read) else {
            return;
        };
        if to.write_all(bytes).and_then(|()| to.flush()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
