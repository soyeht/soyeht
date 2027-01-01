//! Bounded external commands.
//!
//! Every command the engine runs goes through [`run`]. It has a deadline and a
//! byte budget, and a command that misses its deadline is killed with everything it started
//! (its process group on Unix, its job object on Windows) and reported as
//! [`Error::TimedOut`].
//!
//! A command does not outlive the process that started it, however that process ends, since
//! nobody would be left to hold it to its deadline: on Windows the job ends with the last handle
//! to it, and on Unix a small shell ends the groups still running when its pipe from the
//! starter closes: TERM, up to two seconds, then KILL (`system/guard.rs`). What a command that
//! finished left running is not ended, unless the starter dies in the at most 20 ms between the
//! command's end and the poll that sees it.
//!
//! Every start in the engine process goes through one lock, [`starting`], so that no command
//! inherits the pipes of another that is starting at the same moment.
//!
//! A thread that holds the engine's Core lock marks itself with [`forbid`].
//! [`run`] refuses to start a command on a marked thread, so a slow command can
//! never stall the terminal path behind that lock (ADR 0079).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod curl;
mod git;
mod user_units;

#[cfg(unix)]
#[path = "system/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod system;

use std::{
    cell::{Cell, RefCell},
    fmt,
    fs::File,
    io::{self, Read, Write},
    marker::PhantomData,
    process::{Command, ExitStatus},
    rc::Rc,
    sync::{
        Mutex, MutexGuard, PoisonError, TryLockError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub use git::{
    GIT_UNAVAILABLE_MESSAGE, ReadOnlyGit, require_config_environment, require_git_with,
    run_git_with, run_git_with_input,
};
use system::Running;
pub use user_units::leave;

/// How long the pipes may stay open after the command exits.
/// A descendant that left the process group can hold them; it is abandoned.
/// [`starting`] keeps a concurrent start from holding them too.
const PIPE_GRACE: Duration = Duration::from_secs(1);
const FIRST_POLL: Duration = Duration::from_millis(1);
const LONGEST_POLL: Duration = Duration::from_millis(20);
const READ_CHUNK: usize = 8 * 1024;
/// Diagnostic text kept from standard error.
pub const STDERR_BYTES: usize = 16 * 1024;

/// Held while a process starts. A start creates the child's pipes, and a process another
/// thread starts at the same moment can inherit their write ends:
///
/// - On Unix a fork copies every open descriptor, `CLOEXEC` ones included, and drops them only
///   at `exec`. Until the second program image has loaded, which on a loaded macOS host takes
///   seconds because the system assesses the first run of a new binary, it holds the first
///   command's write ends.
/// - macOS has no atomic `pipe2`: `pipe()` and then `fcntl(FD_CLOEXEC)` leave a window in
///   which a concurrent fork inherits the new descriptors for good.
///
/// Either way the first command's output stays open long after it exited, and its collector
/// waits for an end that does not come. One start at a time leaves no overlap. [`run`] holds
/// the lock for its own starts, and every other start in the process uses [`starting`].
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static LOCK_HOLDER: Cell<Option<&'static str>> = const { Cell::new(None) };
    static CANCEL: RefCell<Option<Rc<dyn Fn() -> bool>>> = const { RefCell::new(None) };
}

/// The deadline and output budget of one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub timeout: Duration,
    pub stdout_bytes: usize,
    pub stderr_bytes: usize,
    /// Output streams still open after the command exited (something it started holds them) are
    /// waited for until the timeout rather than for [`PIPE_GRACE`] only: for a command whose
    /// start-up files the person wrote.
    pub streams_until_timeout: bool,
}

impl Limits {
    pub const fn new(timeout: Duration, stdout_bytes: usize) -> Self {
        Self {
            timeout,
            stdout_bytes,
            stderr_bytes: STDERR_BYTES,
            streams_until_timeout: false,
        }
    }
}

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn success(&self) -> bool {
        self.status.success()
    }

    /// Standard error as trimmed text for an error message.
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).trim().to_owned()
    }
}

#[derive(Debug)]
pub enum Error {
    Spawn {
        program: String,
        source: io::Error,
    },
    Wait {
        program: String,
        source: io::Error,
    },
    Read {
        program: String,
        source: io::Error,
    },
    TimedOut {
        program: String,
        after: Duration,
    },
    Cancelled {
        program: String,
    },
    OutputTooLarge {
        program: String,
    },
    /// The input could not be delivered to the command's standard input.
    Write {
        program: String,
        source: io::Error,
    },
    UnderLock {
        program: String,
        holder: &'static str,
    },
    /// `git` was not started: it would open the system installer, or it is not installed.
    GitUnavailable,
    /// `git` is older than the version that reads settings from the environment.
    GitTooOld {
        found: String,
    },
}

/// A failure to run a command logs as a bounded label, never as message text: the text names the
/// program and carries paths.
impl soyeht_platform::log::Failure for Error {
    fn failure_kind(&self) -> String {
        match self {
            Self::Spawn { source, .. } => format!("spawn:{:?}", source.kind()),
            Self::Wait { source, .. } => format!("wait:{:?}", source.kind()),
            Self::Read { source, .. } => format!("read:{:?}", source.kind()),
            Self::Write { source, .. } => format!("write:{:?}", source.kind()),
            Self::TimedOut { .. } => "timed_out".to_owned(),
            Self::Cancelled { .. } => "cancelled".to_owned(),
            Self::OutputTooLarge { .. } => "output_too_large".to_owned(),
            Self::UnderLock { .. } => "under_lock".to_owned(),
            Self::GitUnavailable => "git_not_started".to_owned(),
            Self::GitTooOld { .. } => "git_too_old".to_owned(),
        }
    }
}

impl Error {
    /// `git` cannot be used here: it was not started, or it is too old for what was asked.
    pub fn git_is_unusable(&self) -> bool {
        matches!(self, Self::GitUnavailable | Self::GitTooOld { .. })
    }

    pub fn timed_out(&self) -> bool {
        matches!(self, Self::TimedOut { .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { program, source } => {
                write!(formatter, "{program} did not start: {source}")
            }
            Self::Wait { program, source } => {
                write!(formatter, "{program} could not be awaited: {source}")
            }
            Self::Read { program, source } => {
                write!(formatter, "{program} output could not be read: {source}")
            }
            Self::TimedOut { program, after } => write!(
                formatter,
                "{program} timed out after {} ms and was killed",
                after.as_millis()
            ),
            Self::Cancelled { program } => write!(formatter, "{program} was cancelled"),
            Self::OutputTooLarge { program } => {
                write!(formatter, "{program} output exceeds its byte budget")
            }
            Self::Write { program, source } => {
                write!(formatter, "{program} input could not be written: {source}")
            }
            Self::UnderLock { program, holder } => write!(
                formatter,
                "{program} was refused because the {holder} lock is held; blocking work runs off that lock"
            ),
            Self::GitUnavailable => formatter.write_str(GIT_UNAVAILABLE_MESSAGE),
            Self::GitTooOld { found } => write!(
                formatter,
                "Soyeht needs git 2.31 or newer to run worktrunk without starting programs a repository names ({found}). Update git, then try again."
            ),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Marks the current thread as holding `holder` until the guard drops.
pub fn forbid(holder: &'static str) -> Forbidden {
    Forbidden {
        previous: LOCK_HOLDER.replace(Some(holder)),
        _thread_bound: PhantomData,
    }
}

/// Runs `work` with `cancelled` as the stop check for commands on this thread: a command that
/// starts or runs while `cancelled()` is true is killed and fails with [`Error::Cancelled`].
pub fn with_cancel<T>(cancelled: impl Fn() -> bool + 'static, work: impl FnOnce() -> T) -> T {
    struct Reset(Option<Rc<dyn Fn() -> bool>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CANCEL.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CANCEL.with(|slot| slot.borrow_mut().replace(Rc::new(cancelled)));
    let _reset = Reset(previous);
    work()
}

fn is_cancelled() -> bool {
    CANCEL.with(|slot| slot.borrow().as_ref().is_some_and(|check| check()))
}

/// The lock the current thread holds, if it is marked.
pub fn forbidden() -> Option<&'static str> {
    LOCK_HOLDER.get()
}

/// Restores the previous mark when dropped. It stays on its thread.
pub struct Forbidden {
    previous: Option<&'static str>,
    _thread_bound: PhantomData<*const ()>,
}

impl Drop for Forbidden {
    fn drop(&mut self) {
        LOCK_HOLDER.set(self.previous);
    }
}

/// Runs `start`, which starts the process `program`, with no other start in progress in this
/// process. A thread that holds the Core lock is refused, as [`run`] refuses it: it would make
/// every other start wait behind that lock.
///
/// Hold only the start itself: a handshake with the new process, or anything else that waits,
/// belongs after it, since every other start queues behind this one.
pub fn starting<T>(program: &str, start: impl FnOnce() -> T) -> Result<T> {
    if let Some(holder) = forbidden() {
        return Err(Error::UnderLock {
            program: program.to_owned(),
            holder,
        });
    }
    let _starting = lock_starts();
    Ok(start())
}

fn lock_starts() -> MutexGuard<'static, ()> {
    // The lock guards no data, so a start that panicked left nothing to repair.
    SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

enum WaitOutcome<T> {
    Ready(T),
    TimedOut,
    Cancelled,
}

/// [`starting`], unless another start keeps the lock until `deadline` or the thread is cancelled:
/// the time a command queues behind other starts counts against its own timeout.
fn starting_before<T>(deadline: Instant, start: impl FnOnce() -> T) -> WaitOutcome<T> {
    let mut pause = FIRST_POLL;
    loop {
        if is_cancelled() {
            return WaitOutcome::Cancelled;
        }
        match SPAWN_LOCK.try_lock() {
            Ok(_starting) => return WaitOutcome::Ready(start()),
            Err(TryLockError::Poisoned(poisoned)) => {
                let _starting = poisoned.into_inner();
                return WaitOutcome::Ready(start());
            }
            Err(TryLockError::WouldBlock) => {}
        }
        let now = Instant::now();
        if now >= deadline {
            return WaitOutcome::TimedOut;
        }
        thread::sleep(pause.min(deadline - now));
        pause = (pause * 2).min(LONGEST_POLL);
    }
}

/// What a command leads on Unix, which is what is ended with it. A Windows command leads its
/// job either way, and has no controlling terminal to be parted from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Leads {
    Group,
    Session,
}

/// Runs `command` with no standard input, within `limits`.
pub fn run(command: Command, limits: Limits) -> Result<Output> {
    execute(command, None, Leads::Group, limits)
}

/// [`run`], with the command leading a session of its own, so it has no controlling terminal:
/// for an interactive shell, which would otherwise stop itself when its group is not the
/// terminal's.
pub fn run_in_new_session(command: Command, limits: Limits) -> Result<Output> {
    execute(command, None, Leads::Session, limits)
}

/// Runs `command` with `input` on its standard input, within `limits`.
///
/// The input is written from its own thread and then closed, so a command that
/// answers before it reads everything cannot stall the caller.
pub fn run_with_input(command: Command, input: Vec<u8>, limits: Limits) -> Result<Output> {
    execute(command, Some(input), Leads::Group, limits)
}

/// The pipes of a running command. The input exists only when the caller has input to send.
pub(crate) struct Streams {
    pub(crate) input: Option<File>,
    pub(crate) output: Option<File>,
    pub(crate) error: Option<File>,
}

fn execute(
    command: Command,
    input: Option<Vec<u8>>,
    leads: Leads,
    limits: Limits,
) -> Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    if let Some(holder) = forbidden() {
        return Err(Error::UnderLock { program, holder });
    }
    let deadline = Instant::now() + limits.timeout;
    let timed_out = || Error::TimedOut {
        program: program.clone(),
        after: limits.timeout,
    };
    let mut running =
        match starting_before(deadline, || Running::spawn(command, input.is_some(), leads)) {
            WaitOutcome::Ready(spawned) => spawned.map_err(|source| Error::Spawn {
                program: program.clone(),
                source,
            })?,
            WaitOutcome::TimedOut => return Err(timed_out()),
            WaitOutcome::Cancelled => return Err(Error::Cancelled { program }),
        };
    let streams = running.take_streams();
    let written = input.map(|input| write_in_background(streams.input, input));
    let pipes = Pipes::start((streams.output, streams.error), limits);
    let status = match wait_until(&mut running, deadline) {
        Ok(WaitOutcome::Ready(status)) => {
            running.release();
            status
        }
        Ok(WaitOutcome::TimedOut) => {
            running.kill();
            return Err(timed_out());
        }
        Ok(WaitOutcome::Cancelled) => {
            running.kill();
            return Err(Error::Cancelled { program });
        }
        Err(source) => {
            running.kill();
            return Err(Error::Wait { program, source });
        }
    };
    let grace = Instant::now() + PIPE_GRACE;
    let collected = match pipes
        .collect(if limits.streams_until_timeout {
            grace.max(deadline)
        } else {
            grace
        })
        .map_err(|source| Error::Read {
            program: program.clone(),
            source,
        })? {
        WaitOutcome::Ready(collected) => collected,
        // The caller asked to wait for the streams until the command's own deadline.
        WaitOutcome::TimedOut if limits.streams_until_timeout => return Err(timed_out()),
        WaitOutcome::TimedOut => {
            return Err(Error::Read {
                program,
                source: io::Error::new(
                    io::ErrorKind::TimedOut,
                    "output streams stayed open after the command exited",
                ),
            });
        }
        WaitOutcome::Cancelled => return Err(Error::Cancelled { program }),
    };
    let (Some(stdout), Some(stderr)) = (collected.stdout, collected.stderr) else {
        return Err(Error::OutputTooLarge { program });
    };
    if let Some(written) = written {
        input_delivered(written, Instant::now() + PIPE_GRACE)
            .map_err(|source| Error::Write { program, source })?;
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Starts the thread that writes `input` to the command and closes its standard input.
fn write_in_background(stdin: Option<File>, input: Vec<u8>) -> thread::JoinHandle<io::Result<()>> {
    thread::spawn(move || match stdin {
        Some(mut stdin) => stdin.write_all(&input),
        None => Err(io::Error::from(io::ErrorKind::NotConnected)),
    })
}

/// Whether the input reached the command. A command that exited without reading it
/// all closes the pipe, which its exit status reports instead. A writer still blocked
/// at `deadline` is held by a process that left the group, and is abandoned.
fn input_delivered(
    writer: thread::JoinHandle<io::Result<()>>,
    deadline: Instant,
) -> io::Result<()> {
    while !writer.is_finished() {
        if Instant::now() >= deadline {
            return Ok(());
        }
        thread::sleep(FIRST_POLL);
    }
    match writer.join() {
        Ok(Err(error)) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
        Ok(_) => Ok(()),
        // ignored: the panic becomes the error the caller gets.
        Err(_) => Err(io::Error::other("input writer panicked")),
    }
}

fn wait_until(child: &mut Running, deadline: Instant) -> io::Result<WaitOutcome<ExitStatus>> {
    let mut pause = FIRST_POLL;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(WaitOutcome::Ready(status));
        }
        if is_cancelled() {
            return Ok(WaitOutcome::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(WaitOutcome::TimedOut);
        }
        thread::sleep(pause.min(deadline - now));
        pause = (pause * 2).min(LONGEST_POLL);
    }
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

/// Captured output; `None` marks a stream that went over its budget.
struct Collected {
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
}

struct Pipes {
    receiver: Receiver<(Stream, io::Result<Option<Vec<u8>>>)>,
    open: usize,
}

impl Pipes {
    fn start((stdout, stderr): (Option<File>, Option<File>), limits: Limits) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut open = 0;
        if let Some(stdout) = stdout {
            read_in_background(stdout, Stream::Stdout, limits.stdout_bytes, &sender);
            open += 1;
        }
        if let Some(stderr) = stderr {
            read_in_background(stderr, Stream::Stderr, limits.stderr_bytes, &sender);
            open += 1;
        }
        Self { receiver, open }
    }

    /// Waits for every open reader until `deadline`, stopping on cancellation.
    fn collect(self, deadline: Instant) -> io::Result<WaitOutcome<Collected>> {
        let mut collected = Collected {
            stdout: Some(Vec::new()),
            stderr: Some(Vec::new()),
        };
        for _ in 0..self.open {
            let (stream, bytes) = match self.receive_before(deadline) {
                WaitOutcome::Ready(message) => message,
                WaitOutcome::TimedOut => return Ok(WaitOutcome::TimedOut),
                WaitOutcome::Cancelled => return Ok(WaitOutcome::Cancelled),
            };
            let bytes = bytes?;
            match stream {
                Stream::Stdout => collected.stdout = bytes,
                Stream::Stderr => collected.stderr = bytes,
            }
        }
        Ok(WaitOutcome::Ready(collected))
    }

    fn receive_before(
        &self,
        deadline: Instant,
    ) -> WaitOutcome<(Stream, io::Result<Option<Vec<u8>>>)> {
        loop {
            if is_cancelled() {
                return WaitOutcome::Cancelled;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.receiver.recv_timeout(remaining.min(LONGEST_POLL)) {
                Ok(message) => return WaitOutcome::Ready(message),
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return WaitOutcome::TimedOut;
                }
            }
        }
    }
}

fn read_in_background<R: Read + Send + 'static>(
    reader: R,
    stream: Stream,
    limit: usize,
    sender: &Sender<(Stream, io::Result<Option<Vec<u8>>>)>,
) {
    let sender = sender.clone();
    let fail_on_overflow = matches!(stream, Stream::Stdout);
    thread::spawn(move || {
        // ignored: the receiver is gone once the deadline passed; nobody is left to read this result.
        let _ = sender.send((stream, read_bounded(reader, limit, fail_on_overflow)));
    });
}

/// Reads to the end. Bytes past `limit` are drained so the writer never blocks; when
/// `fail_on_overflow` is true, overflowing returns `None`, otherwise the first `limit` bytes
/// are kept.
fn read_bounded(
    mut reader: impl Read,
    limit: usize,
    fail_on_overflow: bool,
) -> io::Result<Option<Vec<u8>>> {
    let mut kept = Vec::new();
    let mut over = false;
    let mut chunk = [0_u8; READ_CHUNK];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => return Ok((!over || !fail_on_overflow).then_some(kept)),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if over {
            continue;
        }
        if kept.len().saturating_add(count) > limit {
            over = true;
            if fail_on_overflow {
                kept = Vec::new();
            } else {
                let room = limit.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..room]);
            }
        } else {
            kept.extend_from_slice(&chunk[..count]);
        }
    }
}

#[cfg(test)]
mod tests;
