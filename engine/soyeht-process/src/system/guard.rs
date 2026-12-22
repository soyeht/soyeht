//! Ending the commands this process leaves behind when it dies.
//!
//! On Windows a command runs in a job that ends with the last handle to it, so it dies with the
//! process that started it. On Unix it leads a group of its own and would outlive a killed or
//! crashed starter. This gives Unix the same rule: one shell for the whole process, started with
//! the first command, reads from a pipe the groups that start (`+ <group>`) and those that are
//! over (`- <group>`). The pipe closes when this process ends, in any way; the shell then kills
//! the groups still listed, and exits.
//!
//! It asks them to stop first (TERM), waits up to two seconds for them to be gone and kills
//! those that are not (KILL): the end of the starter interrupts a command at any moment, and a
//! git killed outright leaves its lock files in the person's repository. The wait needs `sleep`:
//! `read -t` is not POSIX, and `/bin/sleep` is not on every system (NixOS has only `/bin/sh`),
//! so the shell finds it with `command -p`, POSIX's way to the standard utilities whatever the
//! environment. Without one the wait ends at once and the groups are killed.
//!
//! The shell does not signal a number another process may have been given: a group is listed
//! only while its leader is a child of this process that is not reaped, which reserves the
//! number. Once the starter is gone nothing reserves it, so a group found gone during the wait
//! is never signalled again. A command that just ended is the exception to what is ended:
//! until the poll that sees it (at most [`crate::LONGEST_POLL`]) its group is still listed, and
//! a starter that dies right then ends what the command left running in it.

use soyeht_platform::{
    log::{self, Failure as _, streak::Streak},
    process::end_child,
};
use std::{
    collections::BTreeSet,
    io::{self, Write},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Builtins only, so it needs no `PATH`. It ignores the stop signals: only the end of the pipe,
/// which is the end of its starter, ends it.
/// A line whose group is no number of a command's (0 and 1 would reach far more) is skipped.
const SCRIPT: &str = r#"trap '' HUP INT QUIT TERM
live=' '
while read -r change group; do
  case $group in ''|*[!0-9]*|0|1) continue ;; esac
  case $change in
    +) live="$live$group " ;;
    -) case $live in *" $group "*) live="${live%% $group *} ${live#* $group }" ;; esac ;;
  esac
done
for group in $live; do kill -TERM "-$group"; done
tries=20
while [ "$tries" -gt 0 ]; do
  left=
  for group in $live; do kill -0 "-$group" && left="$left $group"; done
  live=$left
  [ -n "$live" ] || break
  command -p sleep 0.1
  tries=$((tries - 1))
done
for group in $live; do kill -KILL "-$group"; done"#;

const SHELL: &str = "/bin/sh";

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
    /// The shell's program, which a test replaces.
    program: &'static str,
    shell: Option<(Child, ChildStdin)>,
    /// The groups listed, which a shell that replaces a dead one is told again.
    live: BTreeSet<u32>,
    /// A shell that cannot be started or told fails for every command: said once, and again
    /// when the reason changes or it works again.
    failures: Streak,
}

impl Guard {
    const fn new() -> Self {
        Self {
            program: SHELL,
            shell: None,
            live: BTreeSet::new(),
            failures: Streak::once(),
        }
    }

    fn watch(&mut self, leader: u32) {
        // Listed once however often it is asked, so that one `-` takes it off.
        if self.live.insert(leader) && !self.tell('+', leader) {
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
        match start(self.program) {
            Ok(shell) => {
                self.shell = Some(shell);
                for group in self.live.clone() {
                    self.tell('+', group);
                }
            }
            Err(error) => self.failed("process.guard_start_failed", &error),
        }
    }

    fn forget(&mut self, leader: u32) {
        // A shell that still takes the end of a command works: a new one that dies at once does
        // not get this far.
        if self.live.remove(&leader) && self.tell('-', leader) && self.failures.succeed().is_some()
        {
            log::event("process.guard_recovered", &[]);
        }
    }

    /// Sends one change in one write, so the shell never reads part of it. A shell that cannot
    /// be told is ended, so that the next command starts another. A shell someone stopped
    /// (SIGSTOP) reads nothing: once its pipe is full this write waits, and every start of a
    /// command with it, until the shell goes on or is ended.
    fn tell(&mut self, change: char, group: u32) -> bool {
        let Some((_, pipe)) = self.shell.as_mut() else {
            return false;
        };
        let Err(error) = pipe.write_all(format!("{change} {group}\n").as_bytes()) else {
            return true;
        };
        self.failed("process.guard_lost", &error);
        if let Some((mut shell, pipe)) = self.shell.take() {
            // Killed before its pipe closes: it must not take the close for this process's end.
            end_child(&mut shell);
            drop(pipe);
        }
        false
    }

    fn failed(&mut self, event: &str, error: &io::Error) {
        if self
            .failures
            .fail(&format!("{event}:{}", error.failure_kind()))
        {
            log::failure(event, error);
        }
    }
}

fn start(program: &str) -> io::Result<(Child, ChildStdin)> {
    let mut shell = Command::new(program)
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

    fn ended(mut child: Child) -> bool {
        child.wait().unwrap().signal() == Some(libc::SIGTERM)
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

        assert!(ended(first));
        assert!(ended(last));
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

        assert!(ended(first));
        assert!(ended(second));
    }

    #[test]
    fn a_group_watched_twice_is_off_the_list_after_one_forget() {
        let mut guard = Guard::new();
        let mut twice = leader();
        watch_started(&mut guard, &twice);
        watch_started(&mut guard, &twice);
        guard.forget(twice.id());

        end(guard);

        assert_eq!(twice.try_wait().unwrap(), None, "a forgotten group was hit");
        drop(twice.stdin.take());
        assert!(twice.wait().unwrap().signal().is_none());
    }

    #[test]
    fn a_line_that_names_no_commands_group_signals_nothing() {
        let (mut shell, mut pipe) = crate::starting("test", || start(SHELL)).unwrap().unwrap();
        // `0` names the shell's own group, which a KILL would end with the shell.
        pipe.write_all(b"+ 0\n+ x\n+ 12x\n+ \n").unwrap();
        drop(pipe);
        let status = shell.wait().unwrap();
        assert!(status.success(), "{status}");
    }

    #[test]
    fn a_shell_that_cannot_start_is_tried_by_every_command_until_it_works() {
        let mut guard = Guard::new();
        guard.program = "/nowhere/sh";
        let child = leader();
        crate::starting("test", || guard.ready()).unwrap();
        watch_started(&mut guard, &child);
        assert!(guard.shell.is_none());
        assert_eq!(guard.failures.attempts(), 2);

        guard.program = SHELL;
        crate::starting("test", || guard.ready()).unwrap();
        guard.forget(child.id());
        assert_eq!(guard.failures.attempts(), 0);

        watch_started(&mut guard, &child);
        end(guard);
        assert!(ended(child));
    }
}
