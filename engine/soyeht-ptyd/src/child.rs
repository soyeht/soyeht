//! A process the supervisor started, and the way to end it together with what it started.

#[cfg(unix)]
#[path = "child/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "child/windows.rs"]
pub(crate) mod system;

pub use system::{Child, ExitWaiter};

/// How much of a child's processes ending it reaches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reach {
    /// The child and its process group. On Unix a process a person detached from the shell with
    /// its own session stays. On Windows the job holds every process of the child, so this
    /// reaches the whole tree.
    Group,
    /// The child and everything below it, including processes that left its group.
    Tree,
}

use soyeht_platform::log;
use std::{
    io, thread,
    time::{Duration, Instant},
};

/// How long ending a child waits for it to be gone while the caller holds its lock.
pub(crate) const REAP_LIMIT: Duration = Duration::from_secs(2);

/// The first pause between two looks at children that were killed and are not yet gone. A killed
/// child is usually gone within a millisecond or two, so the pause starts short and doubles up to
/// [`LAST_PAUSE`] for one that is slow to go.
pub(crate) const FIRST_PAUSE: Duration = Duration::from_micros(500);
pub(crate) const LAST_PAUSE: Duration = Duration::from_millis(5);

impl Child {
    /// Ends the child as far as `reach` says and collects its exit; true when it was collected.
    /// The wait is bounded because callers hold the child's lock, which the exit watcher and
    /// every other request need. A child that outlasts the limit is left to the exit watcher,
    /// which collects it when it does end: use this for a child that has a watcher, and
    /// [`Child::discard`] for one that has none.
    pub fn end(&mut self, reach: Reach) -> bool {
        Self::end_together(&mut [(self, reach)])
    }

    /// [`Child::end`] for several children at once: all are ended first, with one read of the
    /// process table (`Child::kill_together`), and then all are waited for under one limit that
    /// starts before the first is ended, so the wait is that of the slowest child and not the sum
    /// of them. True when every one was collected.
    pub fn end_together(children: &mut [(&mut Child, Reach)]) -> bool {
        let deadline = Instant::now() + REAP_LIMIT;
        let ended: Vec<(&Child, Reach)> = children
            .iter()
            .map(|(child, reach)| (&**child, *reach))
            .collect();
        Self::kill_together(&ended);
        let mut pause = FIRST_PAUSE;
        let mut collected = true;
        let mut waiting: Vec<usize> = (0..children.len()).collect();
        loop {
            waiting.retain(|&at| match children[at].0.gone() {
                Ok(gone) => !gone,
                Err(error) => {
                    log::failure("ptyd.child_wait_failed", &error);
                    collected = false;
                    false
                }
            });
            if waiting.is_empty() {
                return collected;
            }
            if Instant::now() >= deadline {
                log::event(
                    "ptyd.child_still_running_after_kill",
                    &[("count", &waiting.len().to_string())],
                );
                return false;
            }
            thread::sleep(pause);
            pause = (pause * 2).min(LAST_PAUSE);
        }
    }

    /// Whether the child's exit is collected and nothing of it is left.
    pub(crate) fn gone(&mut self) -> io::Result<bool> {
        Ok(self.try_wait()?.is_some() && !self.survivors()?)
    }

    /// Ends a child that has no exit watcher (a spawn that failed part-way) and makes sure it is
    /// collected: one that outlasts the bounded wait moves to a thread that waits for it, so no
    /// zombie stays in the long-lived supervisor.
    pub fn discard(mut self, reach: Reach) {
        if self.end(reach) {
            return;
        }
        let reaper = thread::Builder::new()
            .name("ptyd-reap".into())
            .spawn(move || {
                if let Err(error) = self.wait() {
                    log::failure("ptyd.child_wait_failed", &error);
                }
            });
        if let Err(error) = reaper {
            log::failure("ptyd.reaper_spawn_failed", &error);
        }
    }
}

/// How a process ended: its exit code, or none when a signal or the system ended it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Exit(pub Option<i32>);

impl Exit {
    pub fn code(self) -> Option<i32> {
        self.0
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    fn sleeper() -> Child {
        let inner = Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        Child::new(inner)
    }

    #[test]
    fn ending_a_running_child_collects_it() {
        let mut child = sleeper();
        assert!(child.end(Reach::Group));
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn ending_a_child_that_already_ended_collects_it_too() {
        let mut child = sleeper();
        assert!(child.end(Reach::Group));
        assert!(child.end(Reach::Group));
    }

    #[test]
    fn a_discarded_child_is_gone_when_discard_returns() {
        let child = sleeper();
        let pid = child.id();
        child.discard(Reach::Group);
        // SAFETY: signal 0 only checks whether the process exists; a reaped child does not.
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        assert!(!alive, "the discarded child is still there");
    }

    #[test]
    fn a_waiter_returns_when_the_child_ends_and_leaves_it_to_be_collected() {
        let mut child = sleeper();
        let waiter = child.exit_waiter();
        let (done, ended) = std::sync::mpsc::channel();
        thread::spawn(move || done.send(waiter.wait()));
        // The wait does not hold the child, so ending it from here is possible.
        child.kill(Reach::Group);
        // A waiter that never returns fails the test instead of hanging it.
        ended
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(child.try_wait().unwrap(), Some(Exit(None)));
    }

    #[test]
    fn a_waiter_returns_for_a_child_the_owner_already_collected() {
        let mut child = sleeper();
        let waiter = child.exit_waiter();
        assert!(child.end(Reach::Group));
        let (done, ended) = std::sync::mpsc::channel();
        thread::spawn(move || done.send(waiter.wait()));
        ended
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
    }
}
