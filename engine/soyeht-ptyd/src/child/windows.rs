use super::{Exit, Reach};
use soyeht_platform::process::windows::{Console, Job, Spawned};
use std::{io, os::windows::io::OwnedHandle, sync::Arc, time::Duration};
use windows_sys::Win32::System::Threading::INFINITE;

/// How long ending a child waits for its processes to be gone. They are gone in milliseconds;
/// the bound only keeps a stuck process from holding the caller's lock for good.
const END_WAIT: Duration = Duration::from_secs(2);

/// A child in its own job, with the pseudo console it runs on when it has one. The job holds
/// everything the child starts, so ending it ends the whole tree.
pub struct Child {
    spawned: Arc<Spawned>,
    pid: u32,
    console: Option<Arc<Console>>,
    exit: Option<Exit>,
}

impl Child {
    pub(crate) fn new(
        process: OwnedHandle,
        pid: u32,
        job: Job,
        console: Option<Arc<Console>>,
    ) -> Self {
        Self {
            spawned: Arc::new(Spawned::new(process, job)),
            pid,
            console,
            exit: None,
        }
    }

    pub fn id(&self) -> u32 {
        self.pid
    }

    /// A handle that blocks until this child has ended, without holding the child itself, so the
    /// kill and close paths can take the child's lock while it waits.
    pub fn exit_waiter(&self) -> ExitWaiter {
        ExitWaiter(Arc::clone(&self.spawned))
    }

    pub fn try_wait(&mut self) -> io::Result<Option<Exit>> {
        self.wait_for(0)
    }

    pub fn wait(&mut self) -> io::Result<Exit> {
        loop {
            if let Some(exit) = self.wait_for(INFINITE)? {
                return Ok(exit);
            }
        }
    }

    fn wait_for(&mut self, milliseconds: u32) -> io::Result<Option<Exit>> {
        if let Some(exit) = self.exit {
            return Ok(Some(exit));
        }
        let Some(code) = self.spawned.wait_exit(milliseconds)? else {
            return Ok(None);
        };
        // A terminal's output pipe stays open until its console closes; closing it now ends the
        // pipe once the program's last output has been read. The caller holds the lock around
        // this child, and the close waits for the reader, so it happens on another thread.
        if let Some(console) = &self.console {
            console.close_in_background();
        }
        let exit = Exit(Some(code as i32));
        self.exit = Some(exit);
        Ok(Some(exit))
    }

    /// The processes the child's job holds, a process before what it started.
    pub(crate) fn programs(&self) -> io::Result<Vec<soyeht_platform::process::inspect::Program>> {
        self.spawned.programs()
    }

    /// Whether the process `pid` is in the child's job and has not ended.
    pub(crate) fn holds_running(&self, pid: u32) -> io::Result<bool> {
        self.spawned.holds_running(pid)
    }

    /// Ends the child and everything it started: the job holds all of it, so both reaches are
    /// the same.
    pub fn kill(&self, _: Reach) {
        if let Err(error) = self.spawned.kill_tree(END_WAIT) {
            soyeht_platform::log::failure("ptyd.kill_tree_failed", &error);
        }
    }

    /// Ends the jobs of several children without waiting for any of them: the caller waits for
    /// all together (`survivors`), so a batch costs one wait and not one for each child.
    pub(super) fn kill_together(children: &[(&Child, Reach)]) {
        for (child, _) in children {
            if let Err(error) = child.spawned.terminate_tree() {
                soyeht_platform::log::failure("ptyd.kill_tree_failed", &error);
            }
        }
    }

    /// Whether the job still holds a process: ending a job is asynchronous, and the child's own
    /// exit is not all there is to wait for.
    pub(super) fn survivors(&self) -> io::Result<bool> {
        Ok(!self.spawned.tree_is_gone()?)
    }

    /// Hangs up the child's terminal, as closing its window would. A child without a terminal
    /// is ended, because a hang-up has nothing to reach.
    pub fn request_stop(&self) {
        match &self.console {
            Some(console) => console.close_in_background(),
            None => self.kill(Reach::Tree),
        }
    }
}

/// Waits for a child to end. The child's own exit status stays with [`Child::try_wait`].
pub struct ExitWaiter(Arc<Spawned>);

impl ExitWaiter {
    /// Blocks until the child has ended.
    pub fn wait(&self) -> io::Result<()> {
        self.0.wait_exit(INFINITE).map(|_| ())
    }
}
