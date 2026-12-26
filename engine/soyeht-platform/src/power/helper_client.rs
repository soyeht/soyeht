//! The engine's side of the power helper: one connection that asks the helper to keep the
//! computer awake with the lid closed, and says so again every [`HEARTBEAT`] (ADR 0193).
//!
//! The connection is the hold. When this value is dropped, or the process ends however it ends,
//! the connection closes and the helper lets go. A helper that is not there, or that does not
//! answer, is not an error of the hold: the idle assertion stands and the lid is not covered
//! ([`Lid::Uncovered`], or [`Lid::NeedsApproval`] on a laptop that has no approved helper).

use super::{
    Lid,
    helper::{HEARTBEAT, MAX_LINE, Reply, Request},
};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

/// How many beats in a row must find no helper before the engine asks the person to approve it.
const MISSES_BEFORE_APPROVAL: u32 = 2;
/// How long the helper may take to answer a line.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);

struct Shared {
    socket: PathBuf,
    /// What `Uncovered` becomes when the helper is not there: the engine says "approve it" only on
    /// a computer that has a lid.
    missing: Lid,
    floor: AtomicU8,
    stop: AtomicBool,
    /// The connection (when there is one) and the last answer, behind the one lock the heartbeat
    /// and the readers take.
    link: Mutex<Link>,
    wake: Condvar,
}

struct Link {
    stream: Option<UnixStream>,
    lid: Lid,
    /// Beats in a row that found no helper. One miss is a helper that is restarting (an update, a
    /// crash, launchd's throttle); only a helper that stays away is "approve it".
    misses: u32,
}

/// The connection to the helper and the thread that keeps it alive.
#[derive(Debug)]
pub(super) struct Helper {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Shared").finish_non_exhaustive()
    }
}

fn locked(link: &Mutex<Link>) -> MutexGuard<'_, Link> {
    link.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One request and its answer, on a connection that closes on any failure.
fn exchange(stream: &mut UnixStream, request: Request) -> io::Result<Reply> {
    stream.write_all(request.line().as_bytes())?;
    let mut line = Vec::with_capacity(MAX_LINE);
    let mut byte = [0u8; 1];
    loop {
        if stream.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if byte[0] == b'\n' {
            break;
        }
        if line.len() >= MAX_LINE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        line.push(byte[0]);
    }
    std::str::from_utf8(&line)
        .ok()
        .and_then(Reply::parse)
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn connect(socket: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(ANSWER_WITHIN))?;
    stream.set_write_timeout(Some(ANSWER_WITHIN))?;
    Ok(stream)
}

/// Says `remove` to the helper at `socket`, and succeeds only when it answers `removed`. The whole
/// exchange ends within `within`, however slowly the other side speaks.
pub(super) fn remove(socket: PathBuf, within: Duration) -> io::Result<()> {
    let (answer, answered) = mpsc::channel();
    std::thread::Builder::new()
        .name("soyeht-power-remove".to_owned())
        .spawn(move || {
            let said = connect(&socket)
                .and_then(|mut stream| exchange(&mut stream, Request::Remove))
                .and_then(|reply| match reply {
                    Reply::Removed => Ok(()),
                    _ => Err(io::Error::other("the helper did not remove itself")),
                });
            // ignored: a caller that gave up is no longer listening
            let _ = answer.send(said);
        })?;
    answered
        .recv_timeout(within)
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

impl Shared {
    /// Says `hold` once, connecting first when there is no connection, and records the answer.
    fn beat(&self) {
        let floor = self.floor.load(Ordering::Relaxed);
        let request = Request::Hold {
            floor_percent: floor,
        };
        let mut link = locked(&self.link);
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        if link.stream.is_none() {
            match connect(&self.socket) {
                Ok(stream) => {
                    link.stream = Some(stream);
                    link.misses = 0;
                }
                Err(error) => {
                    let absent = matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    );
                    link.misses = if absent { link.misses + 1 } else { 0 };
                    link.lid = if link.misses >= MISSES_BEFORE_APPROVAL {
                        self.missing
                    } else {
                        Lid::Uncovered
                    };
                    return;
                }
            }
        }
        let answer = link.stream.as_mut().map(|stream| exchange(stream, request));
        match answer {
            Some(Ok(Reply::Held)) => link.lid = Lid::Covered,
            Some(Ok(_)) => link.lid = Lid::Uncovered,
            _ => {
                // The helper closed the connection (it refused this program, or it ended) or
                // spoke nonsense: the next beat connects again.
                link.stream = None;
                link.lid = Lid::Uncovered;
            }
        }
    }
}

impl Helper {
    /// Connects to the helper at `socket` and says `hold`, then keeps saying it. The answer to
    /// the first line is in [`Helper::lid`] when this returns. `last` is what an earlier connection
    /// said of the lid: after one that waited for the approval, a helper that is still not there
    /// waits for it at the first miss.
    pub(super) fn start(socket: PathBuf, floor_percent: u8, missing: Lid, last: Lid) -> Self {
        let misses = if last == Lid::NeedsApproval {
            MISSES_BEFORE_APPROVAL - 1
        } else {
            0
        };
        let shared = Arc::new(Shared {
            socket,
            missing,
            floor: AtomicU8::new(floor_percent.min(100)),
            stop: AtomicBool::new(false),
            link: Mutex::new(Link {
                stream: None,
                lid: Lid::Uncovered,
                misses,
            }),
            wake: Condvar::new(),
        });
        shared.beat();
        let kept = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("soyeht-power-helper".to_owned())
            .spawn(move || {
                let mut link = locked(&kept.link);
                while !kept.stop.load(Ordering::Relaxed) {
                    link = kept
                        .wake
                        .wait_timeout(link, HEARTBEAT)
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0;
                    if kept.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    drop(link);
                    kept.beat();
                    link = locked(&kept.link);
                }
            })
            // ignored: with no thread there is no heartbeat, and the helper lets go by its silence
            .ok();
        Self { shared, thread }
    }

    /// What the helper last said.
    pub(super) fn lid(&self) -> Lid {
        locked(&self.shared.link).lid
    }

    /// The floor the next `hold` carries.
    pub(super) fn set_floor(&self, floor_percent: u8) {
        self.shared
            .floor
            .store(floor_percent.min(100), Ordering::Relaxed);
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        {
            // Said while no beat is in flight, so the helper hears the end and not a silence.
            let mut link = locked(&self.shared.link);
            if let Some(stream) = link.stream.as_mut() {
                // ignored: the connection is closed next, which the helper reads the same way
                let _ = stream.write_all(Request::Release.line().as_bytes());
            }
            link.stream = None;
            link.lid = Lid::Uncovered;
        }
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            // ignored: a heartbeat thread that panicked has nothing left to release
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::BufRead, io::BufReader, os::unix::net::UnixListener};

    /// A helper that answers each line from `answers` and reports each line it read.
    fn serve(
        directory: &std::path::Path,
        answers: Vec<Reply>,
    ) -> (PathBuf, mpsc::Receiver<String>, JoinHandle<()>) {
        let socket = directory.join("power.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (sender, lines) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            for answer in answers {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                sender.send(line.trim_end().to_owned()).unwrap();
                writer.write_all(answer.line().as_bytes()).unwrap();
            }
            let mut rest = String::new();
            while reader.read_line(&mut rest).unwrap_or(0) > 0 {
                sender.send(rest.trim_end().to_owned()).unwrap();
                rest.clear();
            }
        });
        (socket, lines, thread)
    }

    fn directory(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("soyeht-lid-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_helper_that_holds_covers_the_lid_and_hears_the_floor_and_the_end() {
        let directory = directory("held");
        let (socket, lines, server) = serve(&directory, vec![Reply::Held]);
        let helper = Helper::start(socket, 30, Lid::NeedsApproval, Lid::Uncovered);
        assert_eq!(helper.lid(), Lid::Covered);
        assert_eq!(lines.recv().unwrap(), "hold 30");
        drop(helper);
        assert_eq!(lines.recv().unwrap(), "release");
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_helper_that_lifted_the_flag_leaves_the_lid_uncovered() {
        let directory = directory("lifted");
        let (socket, _lines, server) = serve(
            &directory,
            vec![Reply::Lifted(super::super::helper::Lifted::Battery)],
        );
        let helper = Helper::start(socket, 20, Lid::NeedsApproval, Lid::Uncovered);
        assert_eq!(helper.lid(), Lid::Uncovered);
        drop(helper);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_helper_that_stays_away_needs_approval_on_a_laptop_and_is_just_missing_elsewhere() {
        let directory = directory("missing");
        let socket = directory.join("power.sock");
        let laptop = Helper::start(socket.clone(), 20, Lid::NeedsApproval, Lid::Uncovered);
        assert_eq!(
            laptop.lid(),
            Lid::Uncovered,
            "one miss is a helper that is restarting"
        );
        laptop.shared.beat();
        assert_eq!(laptop.lid(), Lid::NeedsApproval);
        let desktop = Helper::start(socket, 20, Lid::Uncovered, Lid::Uncovered);
        desktop.shared.beat();
        assert_eq!(desktop.lid(), Lid::Uncovered);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn after_a_wait_for_approval_the_first_miss_already_waits_and_a_helper_that_is_there_holds() {
        let directory = directory("waited");
        let socket = directory.join("power.sock");
        let waiting = Helper::start(socket.clone(), 20, Lid::NeedsApproval, Lid::NeedsApproval);
        assert_eq!(waiting.lid(), Lid::NeedsApproval);
        drop(waiting);
        let (socket, _lines, server) = serve(&directory, vec![Reply::Held]);
        let approved = Helper::start(socket, 20, Lid::NeedsApproval, Lid::NeedsApproval);
        assert_eq!(approved.lid(), Lid::Covered);
        drop(approved);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_helper_that_comes_back_between_beats_is_never_reported_missing() {
        let directory = directory("restart");
        let socket = directory.join("power.sock");
        let helper = Helper::start(socket.clone(), 20, Lid::NeedsApproval, Lid::Uncovered);
        assert_eq!(helper.lid(), Lid::Uncovered, "the first miss");
        let (_, _lines, server) = serve(&directory, vec![Reply::Held]);
        helper.shared.beat();
        assert_eq!(helper.lid(), Lid::Covered);
        assert_eq!(locked(&helper.shared.link).misses, 0);
        drop(helper);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_helper_that_closes_the_connection_without_an_answer_leaves_the_lid_uncovered() {
        let directory = directory("refused");
        let socket = directory.join("power.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            drop(listener.accept().unwrap());
        });
        let helper = Helper::start(socket, 20, Lid::NeedsApproval, Lid::Uncovered);
        assert_eq!(helper.lid(), Lid::Uncovered);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_floor_is_never_over_one_hundred() {
        let directory = directory("floor");
        let helper = Helper::start(
            directory.join("none.sock"),
            250,
            Lid::Uncovered,
            Lid::Uncovered,
        );
        assert_eq!(helper.shared.floor.load(Ordering::Relaxed), 100);
        helper.set_floor(200);
        assert_eq!(helper.shared.floor.load(Ordering::Relaxed), 100);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_remove_succeeds_only_when_the_helper_says_it_removed_itself() {
        for (name, answer, removed) in [
            ("gone", Reply::Removed, true),
            ("kept", Reply::Error, false),
            ("odd", Reply::Released, false),
        ] {
            let directory = directory(name);
            let (socket, lines, server) = serve(&directory, vec![answer]);
            assert_eq!(remove(socket, ANSWER_WITHIN).is_ok(), removed, "{name}");
            assert_eq!(lines.recv().unwrap(), "remove");
            server.join().unwrap();
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn a_helper_that_does_not_answer_a_remove_is_given_up_on() {
        let directory = directory("mute");
        let socket = directory.join("power.sock");
        assert!(
            remove(socket.clone(), ANSWER_WITHIN).is_err(),
            "no helper at all"
        );
        let listener = UnixListener::bind(&socket).unwrap();
        let (done, hold) = mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let held = listener.accept().unwrap();
            // ignored: the sender is dropped to end the wait
            let _ = hold.recv();
            drop(held);
        });
        let gave_up = remove(socket, Duration::from_millis(200));
        assert_eq!(gave_up.unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(done);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}
