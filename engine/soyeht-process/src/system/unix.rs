//! A command that leads its own process group, which is ended as a whole: killed at its
//! deadline by [`Running::kill`], and by the [`guard`] when this process ends while it runs.

mod guard;

use crate::{Leads, Streams};
use soyeht_platform::process::{end_child, has_exited, kill_tree, lead_new_session};
use std::{
    fs::File,
    io,
    os::{fd::OwnedFd, unix::process::CommandExt},
    process::{Child, Command, ExitStatus, Stdio},
};

pub(crate) struct Running(Child);

impl Running {
    /// Starts `command` with both output streams piped, and standard input piped when the
    /// caller has `input` to send, closed otherwise.
    pub(crate) fn spawn(mut command: Command, input: bool, leads: Leads) -> io::Result<Self> {
        command
            .stdin(if input { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // The leader of a session leads its group too.
        match leads {
            Leads::Group => {
                command.process_group(0);
            }
            Leads::Session => {
                lead_new_session(&mut command);
            }
        }
        // The guard is there before the command is, so a starter killed before the command is
        // listed leaves it running only in the time of one write.
        guard::ready();
        let child = command.spawn()?;
        guard::watch(child.id());
        Ok(Self(child))
    }

    /// The command's pipes, once.
    pub(crate) fn take_streams(&mut self) -> Streams {
        let file = |fd: OwnedFd| File::from(fd);
        Streams {
            input: self.0.stdin.take().map(OwnedFd::from).map(file),
            output: self.0.stdout.take().map(OwnedFd::from).map(file),
            error: self.0.stderr.take().map(OwnedFd::from).map(file),
        }
    }

    /// The command's exit status, once it has ended. The guard forgets its group first, while
    /// the leader is not reaped yet and the group's number is therefore still the command's.
    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if !has_exited(self.0.id())? {
            return Ok(None);
        }
        guard::forget(self.0.id());
        self.0.try_wait()
    }

    /// Ends the command with everything it started and reaps it.
    pub(crate) fn kill(&mut self) {
        kill_tree(self.0.id());
        guard::forget(self.0.id());
        // The caller reports the timeout; a child that cannot be ended is logged by `end_child`.
        end_child(&mut self.0);
    }

    /// The command finished by itself: what it left running is not ours to end.
    pub(crate) fn release(&self) {}
}
