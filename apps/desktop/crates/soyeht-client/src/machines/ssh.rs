//! The `ssh` route's connection (contract 22, section 4): the system's `ssh` started with the
//! arguments of [`Target`], standard output read for the bridge's greeting, and what follows it
//! handed on as the stream of frames of a local endpoint.

use super::{
    greeting::{Greeting, Preamble},
    route_end::{Exit, Reason},
    target::Target,
};
use crate::transport::Link;
use soyeht_platform::log;
use soyeht_protocol::client_policy::{BRIDGE_GREETING_MS, CAPS_BRIDGE_STDERR_BYTES};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// What one read of standard output or of standard error takes.
const READ_BYTES: usize = 8 * 1024;
/// How long standard error is read after `ssh` ended, for what a descendant that holds the
/// pipe open has not written yet.
const STDERR_GRACE: Duration = Duration::from_secs(1);
/// How long an `ssh` that closed its output is given to end, and how often that is looked at.
const EXIT_WAIT: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(10);
/// How often a wait for the greeting looks at whether the application stopped the engine.
const STOP_POLL: Duration = Duration::from_millis(50);

/// How a route that did not come up ended: the reason, and the kind of the bridge's own log line
/// when it wrote one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEnd {
    pub reason: Reason,
    pub kind: Option<String>,
}

impl RouteEnd {
    fn of(reason: Reason) -> Self {
        Self { reason, kind: None }
    }
}

/// The `ssh` program of this system (section 4.3), or none when there is none to start. On
/// macOS it is `/usr/bin/ssh`; on Linux the first executable `ssh` in a directory of the search
/// path that has an absolute path, never the current directory. On Windows it is
/// `System32\OpenSSH\ssh.exe` in the system directory.
pub fn program() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let path = PathBuf::from("/usr/bin/ssh");
        is_executable(&path).then_some(path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join("ssh"))
            .find(|path| is_executable(path))
    }
    #[cfg(windows)]
    {
        // The OpenSSH client that ships with the system, in the system directory (`SystemRoot`):
        // never one found on the search path, which may be a program of a folder the person does
        // not own.
        let root = PathBuf::from(std::env::var_os("SystemRoot")?);
        let path = root.join("System32").join("OpenSSH").join("ssh.exe");
        (root.is_absolute() && path.is_file()).then_some(path)
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// A running `ssh`. Dropping it ends the program, so a route's `ssh` never outlives it.
pub struct Ssh {
    child: Arc<Mutex<Child>>,
}

impl Drop for Ssh {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        soyeht_platform::process::end_child(&mut child);
    }
}

/// Starts `program` for `target`, waits for the bridge's greeting and returns the stream that
/// follows it. A route that does not come up is told by its reason.
///
/// `stop` ends it all: an `ssh` that is still dialling when the application stops the engine is
/// ended at once, and not left to its own timeouts.
pub fn connect(
    program: &Path,
    target: &Target,
    stop: &Arc<AtomicBool>,
) -> Result<(Link, Ssh), RouteEnd> {
    let mut command = Command::new(program);
    command
        .args(target.arguments())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    soyeht_platform::process::without_window(&mut command);
    let mut child = match soyeht_process::starting("ssh", || command.spawn()) {
        Ok(Ok(child)) => child,
        Ok(Err(error)) => return Err(not_started(&error)),
        Err(error) => return Err(not_started(&error)),
    };
    let (Some(stdin), Some(mut stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        soyeht_platform::process::end_child(&mut child);
        return Err(RouteEnd::of(Reason::SshUnusable));
    };
    let child = Arc::new(Mutex::new(child));
    let ssh = Ssh {
        child: Arc::clone(&child),
    };
    let greeted = Arc::new(AtomicBool::new(false));
    let errors = collect_stderr(stderr, Arc::clone(&greeted));
    let close = {
        let child = Arc::clone(&child);
        move || {
            let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
            // A child that has ended has nothing left to kill.
            if let Err(error) = child.kill()
                && error.kind() != std::io::ErrorKind::InvalidInput
            {
                log::failure("desktop.ssh_close_failed", &error);
            }
        }
    };
    let close: Arc<dyn Fn() + Send + Sync> = Arc::new(close);
    // No greeting within the time, or the application stopping, ends the route, whatever `ssh` is
    // still doing. That the client ended it is recorded: the status of a program that was killed
    // says nothing on Windows.
    let (arrived, deadline) = mpsc::channel::<()>();
    let ended_by_client = Arc::new(AtomicBool::new(false));
    let (watchdog, flag, stop) = (
        Arc::clone(&close),
        Arc::clone(&ended_by_client),
        Arc::clone(stop),
    );
    std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_millis(BRIDGE_GREETING_MS);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match deadline.recv_timeout(left.min(STOP_POLL)) {
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if left > STOP_POLL && !stop.load(Ordering::Relaxed) {
                        continue;
                    }
                    flag.store(true, Ordering::Release);
                    watchdog();
                    return;
                }
                // The greeting came, or the route ended without one.
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    let greeting = read_greeting(&mut stdout);
    // Dropping the sender ends the watchdog, greeted or not.
    drop(arrived);
    match greeting {
        Ok(Greeting::Bridge { frames }) => {
            greeted.store(true, Ordering::Release);
            let link = Link {
                reader: Box::new(std::io::Cursor::new(frames).chain(stdout)),
                writer: Box::new(stdin),
                close,
            };
            Ok((link, ssh))
        }
        Ok(Greeting::Version) => Err(RouteEnd::of(Reason::Version)),
        Ok(Greeting::NotSoyeht) => Err(RouteEnd::of(Reason::NotSoyeht)),
        // The stream ended before a greeting: `ssh` says why, by how it ended.
        Ok(Greeting::Waiting) => Err(ended_without_greeting(&child, &errors, &ended_by_client)),
        Err(error) => {
            log::failure("desktop.ssh_read_failed", &error);
            Err(ended_without_greeting(&child, &errors, &ended_by_client))
        }
    }
}

/// `ssh` could not be started: the failure is logged by its kind, the person sees the reason.
fn not_started(error: &dyn log::Failure) -> RouteEnd {
    log::failure("desktop.ssh_not_started", error);
    RouteEnd::of(Reason::SshUnusable)
}

/// Reads standard output until it says what it is: a bridge, the end of the bridge's story, or
/// the end of the stream (`Waiting`).
fn read_greeting(stdout: &mut impl Read) -> std::io::Result<Greeting> {
    let mut preamble = Preamble::default();
    let mut buffer = [0u8; READ_BYTES];
    loop {
        let taken = stdout.read(&mut buffer)?;
        if taken == 0 {
            return Ok(Greeting::Waiting);
        }
        match preamble.read(&buffer[..taken]) {
            Greeting::Waiting => {}
            answer => return Ok(answer),
        }
    }
}

/// Reads standard error for the whole life of the route, so that an `ssh` with much to say never
/// stops on a full pipe. Before the greeting it keeps the first bytes, for the reason of an end;
/// after it, none.
fn collect_stderr(mut stderr: impl Read + Send + 'static, greeted: Arc<AtomicBool>) -> Stderr {
    let kept = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (finished, done) = mpsc::channel();
    let sink = Arc::clone(&kept);
    std::thread::spawn(move || {
        let mut buffer = [0u8; READ_BYTES];
        // An error or the end of the stream both mean there is no more to read.
        while let Ok(taken) = stderr.read(&mut buffer) {
            if taken == 0 {
                break;
            }
            if !greeted.load(Ordering::Acquire) {
                let mut kept = sink.lock().unwrap_or_else(PoisonError::into_inner);
                let room = CAPS_BRIDGE_STDERR_BYTES.saturating_sub(kept.len());
                kept.extend_from_slice(&buffer[..taken.min(room)]);
            }
        }
        // ignored: the receiver is gone once the route's end was decided without waiting for it.
        let _ = finished.send(());
    });
    Stderr { kept, done }
}

/// The status `ssh` ends with, waiting for it a moment: a program that closed its output and
/// does not end is ended, and has no status.
fn exit_status(child: &mut Child) -> Option<i32> {
    let deadline = Instant::now() + EXIT_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(EXIT_POLL),
            Ok(None) => break,
            Err(error) => {
                log::failure("desktop.ssh_wait_failed", &error);
                break;
            }
        }
    }
    soyeht_platform::process::end_child(child);
    None
}

struct Stderr {
    kept: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

/// The end of a route that never greeted: `ssh`'s own status and what it wrote.
fn ended_without_greeting(
    child: &Mutex<Child>,
    errors: &Stderr,
    ended_by_client: &AtomicBool,
) -> RouteEnd {
    let status = exit_status(&mut child.lock().unwrap_or_else(PoisonError::into_inner));
    // What a descendant of `ssh` still holds open is not waited for.
    // ignored: a timeout only means standard error was not finished, and what came is used.
    let _ = errors.done.recv_timeout(STDERR_GRACE);
    let text = String::from_utf8_lossy(&errors.kept.lock().unwrap_or_else(PoisonError::into_inner))
        .into_owned();
    let exit = Exit {
        greeted: false,
        spawned: true,
        status,
        ended_by_client: ended_by_client.load(Ordering::Acquire),
        stderr: &text,
    };
    RouteEnd {
        reason: exit.reason(),
        kind: exit.bridge_kind(),
    }
}
