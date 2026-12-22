//! Ending the commands this process leaves behind when it dies.
//!
//! On Windows a command runs in a job that ends with the last handle to it, so it dies with the
//! process that started it. On Unix it leads a group of its own and would outlive a killed or
//! crashed starter. This gives Unix the same rule: one shell for the whole process, started with
//! the first command, reads from a pipe the groups that start (`+ <group>`) and those that are
//! over (`- <group>`). The pipe closes when this process ends, in any way; the shell then kills
//! the groups still listed, and exits.
//!
//! The shell never signals a number another process may have been given: a group is listed only
//! while its leader is a child of this process that is not reaped, which reserves the number.

use soyeht_platform::{log, process::end_child};
use std::{
    collections::BTreeSet,
    io::{self, Write},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Builtins only, so it needs no `PATH`. It ignores the stop signals: only the end of the pipe,
/// which is the end of its starter, ends it.
const SCRIPT: &str = r#"trap '' HUP INT QUIT TERM
live=' '
while read -r change group; do
  case $change in
    +) live="$live$group " ;;
    -) case $live in *" $group "*) live="${live%% $group *} ${live#* $group }" ;; esac ;;
  esac
done
for group in $live; do kill -KILL "-$group"; done"#;

static GUARD: Mutex<Guard> = Mutex::new(Guard::new());

/// Starts the shell unless there is one. Call it with no other start in progress, as every start
/// of a process is made.
pub(super) fn ready() {
    lock().ready();
}

/// Lists the group `leader` leads, a child just started. Call it with no other start in progress:
/// it may start the shell again.
pub(super) fn watch(leader: u32) {
    lock().watch(leader);
}

/// Takes the group `leader` leads off the list. Call it before `leader` is reaped.
pub(super) fn forget(leader: u32) {
    lock().forget(leader);
}

fn lock() -> MutexGuard<'static, Guard> {
    // Every change to the list is one step, so a poisoned lock still holds a valid one.
    GUARD.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Guard {
    shell: Option<(Child, ChildStdin)>,
    /// The groups listed, which a shell that replaces a dead one is told again.
    live: BTreeSet<u32>,
}

impl Guard {
    const fn new() -> Self {
        Self {
            shell: None,
            live: BTreeSet::new(),
        }
    }

    fn watch(&mut self, leader: u32) {
        self.live.insert(leader);
        if !self.tell('+', leader) {
            // There is none, or it was ended from outside.
            self.ready();
        }
    }

    /// A new shell is told every listed group. A failure to start one leaves the commands with
    /// their deadlines, and the next command tries again.
    fn ready(&mut self) {
        if self.shell.is_some() {
            return;
        }
        match start() {
            Ok(shell) => {
                self.shell = Some(shell);
                for group in self.live.clone() {
                    self.tell('+', group);
                }
            }
            Err(error) => log::failure("process.guard_start_failed", &error),
        }
    }

    fn forget(&mut self, leader: u32) {
        if self.live.remove(&leader) {
            self.tell('-', leader);
        }
    }

    /// Sends one change in one write, so the shell never reads part of it. A shell that cannot
    /// be told is ended, so that the next command starts another.
    fn tell(&mut self, change: char, group: u32) -> bool {
        let Some((_, pipe)) = self.shell.as_mut() else {
            return false;
        };
        let Err(error) = pipe.write_all(format!("{change} {group}\n").as_bytes()) else {
            return true;
        };
        log::failure("process.guard_lost", &error);
        if let Some((mut shell, pipe)) = self.shell.take() {
            // Killed before its pipe closes: it must not take the close for this process's end.
            end_child(&mut shell);
            drop(pipe);
        }
        false
    }
}

fn start() -> io::Result<(Child, ChildStdin)> {
    let mut shell = Command::new("/bin/sh")
        .args(["-c", SCRIPT, "soyeht-command-guard"])
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own group: a signal sent to this process's group does not end it.
        .process_group(0)
        .spawn()?;
    let pipe = shell
        .stdin
        .take()
        .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
    Ok((shell, pipe))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    /// A group leader that waits for its input to close.
    fn leader() -> Child {
        crate::starting("test", || {
            Command::new("sh")
                .args(["-c", "read line"])
                .stdin(Stdio::piped())
                .process_group(0)
                .spawn()
        })
        .unwrap()
        .unwrap()
    }

    fn watch_started(guard: &mut Guard, leader: &Child) {
        crate::starting("test", || guard.watch(leader.id())).unwrap();
    }

    /// What the end of this process does to the guard: its pipe closes. Returns once the shell
    /// has done its work.
    fn end(mut guard: Guard) {
        let (mut shell, pipe) = guard.shell.take().unwrap();
        drop(pipe);
        shell.wait().unwrap();
    }

    fn killed(mut child: Child) -> bool {
        child.wait().unwrap().signal() == Some(libc::SIGKILL)
    }

    #[test]
    fn a_group_still_listed_is_killed_and_one_that_is_over_is_never_signalled() {
        let mut guard = Guard::new();
        let [first, mut over, last] = [leader(), leader(), leader()];
        for child in [&first, &over, &last] {
            watch_started(&mut guard, child);
        }
        // The guard against pid reuse: a number whose command is over may name anything, here
        // a group that still runs.
        guard.forget(over.id());

        end(guard);

        assert!(killed(first));
        assert!(killed(last));
        assert_eq!(over.try_wait().unwrap(), None, "a forgotten group was hit");
        drop(over.stdin.take());
        assert!(over.wait().unwrap().signal().is_none());
    }

    #[test]
    fn a_shell_that_was_ended_is_replaced_and_told_every_group() {
        let mut guard = Guard::new();
        let first = leader();
        watch_started(&mut guard, &first);
        let (shell, _) = guard.shell.as_mut().unwrap();
        shell.kill().unwrap();
        shell.wait().unwrap();
        let second = leader();
        watch_started(&mut guard, &second);

        end(guard);

        assert!(killed(first));
        assert!(killed(second));
    }
}
