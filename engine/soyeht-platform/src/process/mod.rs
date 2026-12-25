//! Starting a process and ending it together with everything it started.
//!
//! On Unix a child leads its own process group, [`signal_group`] reaches the group and
//! [`kill_tree`] also reaches the descendants that left it. On Windows a child runs in a job
//! object and [`windows::Spawned::kill_tree`] ends the job. Both are the one place the engine
//! knows how to end "a process and what it started". [`detached::spawn_detached`] starts a
//! program that outlives the process that started it. [`end_child`] kills a `std::process::Child`
//! that still runs and reaps it within a bound, the same on every system. [`inspect`] reads what a
//! process runs and which program is in a terminal's foreground. [`places_of_own_processes`] says
//! which folders the processes of this user are from.

pub mod detached;
mod dump;
mod end;
pub mod inspect;
mod places;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
pub mod windows;

use std::{
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

pub use dump::non_dumpable;
pub use end::end_child;
pub use places::places_of_own_processes;
#[cfg(unix)]
pub use unix::{GroupSignal, has_exited, kill_tree, kill_trees, lead_new_session, signal_group};

/// The most parents [`ancestors`] follows: far more than any shell nests.
const MOST_ANCESTORS: usize = 64;

/// The processes above `pid`, its parent first: who started it, as far as each of them still
/// runs. A process whose parent ended is re-parented by the system, so the chain can be shorter
/// than what started it, never longer.
pub fn ancestors(pid: u32) -> Vec<u32> {
    #[cfg(unix)]
    let parent = unix::parent_of();
    #[cfg(windows)]
    let parent = windows::parent_of_process;
    let mut found = Vec::new();
    let mut current = pid;
    while let Some(above) = parent(current) {
        if above == 0 || above == pid || found.contains(&above) || found.len() >= MOST_ANCESTORS {
            break;
        }
        found.push(above);
        current = above;
    }
    found
}

/// Keeps a window from opening for `command` on Windows, where a program started by one with no
/// console of its own would show one. Nothing on any other system.
pub fn without_window(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The program called `name` that is built and installed next to this one; Windows adds `.exe`. It
/// fails when this program's own path is not known, so no caller falls back to a search of `PATH`.
pub fn sibling_executable(name: &str) -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?
        .with_file_name(name)
        .with_extension(std::env::consts::EXE_EXTENSION))
}

/// Asks the program that runs as process `pid` to end: on Unix the stop request that closing a
/// terminal sends (the engine answers it by stopping cleanly; the supervisor has no handler, so
/// it ends at once and so do its terminals, which is what ending it means); on Windows the
/// process is ended at once (what it started goes with it, since each runs in a job). The
/// process is not waited for.
///
/// The caller must have got `pid` from a record that is proof the process is alive and is the
/// one meant (the singleton lock, [`crate::fs::singleton_process`]), never from an old file:
/// a number can name another program once its owner has ended.
///
/// # Errors
/// [`io::ErrorKind::NotFound`] when no such process exists (it has ended already),
/// [`io::ErrorKind::InvalidInput`] for 0, 1 or this process, and the system's error otherwise,
/// such as a process of another account.
pub fn terminate(pid: u32) -> io::Result<()> {
    // 0 and 1 would reach a whole group of processes, or the init process.
    if pid <= 1 || pid == std::process::id() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    #[cfg(unix)]
    {
        unix::terminate(pid)
    }
    #[cfg(windows)]
    {
        windows::terminate(pid)
    }
}

/// How often [`wait_for_exit`] looks at the process.
const EXIT_POLL: Duration = Duration::from_millis(100);

/// Waits until the program that runs as process `pid` has ended, at most `limit`: true when it
/// ended, or when there is no such process. A program that stays alive is left alone. Unlike
/// [`terminate`] it asks nothing of the process.
///
/// # Errors
/// [`io::ErrorKind::InvalidInput`] for 0, 1 or this process, and the system's error when the
/// process cannot be looked at.
pub fn wait_for_exit(pid: u32, limit: Duration) -> io::Result<bool> {
    if pid <= 1 || pid == std::process::id() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let deadline = Instant::now() + limit;
    loop {
        #[cfg(unix)]
        let running = unix::running(pid)?;
        #[cfg(windows)]
        let running = windows::running(pid)?;
        if !running {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(EXIT_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::serialize_processes;
    #[cfg(unix)]
    use std::process::Command;

    #[test]
    fn the_reserved_ids_and_this_process_are_refused() {
        let _serial = serialize_processes();
        for pid in [0, 1, std::process::id()] {
            assert_eq!(
                terminate(pid).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn a_programs_parent_is_its_first_ancestor() {
        let _serial = serialize_processes();
        let found = ancestors(std::process::id());
        #[cfg(unix)]
        assert_eq!(found.first(), Some(&std::os::unix::process::parent_id()));
        assert!(!found.contains(&std::process::id()));
        assert!(!found.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_running_program_is_asked_to_end() {
        let _serial = serialize_processes();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        terminate(child.id()).unwrap();
        let status = child.wait().unwrap();
        assert!(!status.success());
    }

    #[cfg(unix)]
    #[test]
    fn waiting_for_a_program_says_whether_it_ended_and_ends_nothing() {
        let _serial = serialize_processes();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        assert!(!wait_for_exit(pid, Duration::from_millis(200)).unwrap());
        assert!(child.try_wait().unwrap().is_none(), "waiting ends nothing");
        let reaper = std::thread::spawn(move || child.wait().unwrap());
        terminate(pid).unwrap();
        assert!(wait_for_exit(pid, Duration::from_secs(10)).unwrap());
        reaper.join().unwrap();
        assert!(wait_for_exit(0, Duration::ZERO).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_ended_is_not_found() {
        let _serial = serialize_processes();
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(terminate(pid).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
