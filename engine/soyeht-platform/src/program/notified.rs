//! The watch of a program's file on Linux: the kernel says when the file is unlinked, replaced
//! or moved, or its folder moved, and nothing runs until then. A change that leaves a file at the
//! path (an upgrade that renames the new program over the old) starts the watch again on the new
//! file.

use super::watching;
use crate::log;
use std::{
    ffi::CString,
    io,
    os::{
        fd::{AsRawFd as _, FromRawFd as _, OwnedFd},
        unix::ffi::OsStrExt as _,
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// Room for one event with the longest name a file can have, which is what a read needs. Only that
/// something happened is taken from it.
const EVENTS_BYTES: usize =
    std::mem::size_of::<libc::inotify_event>() + libc::NAME_MAX as usize + 1;

/// Starts a thread that runs `action` once `path` has been missing `misses` looks in a row,
/// `poll` apart, after the kernel reported a change to it. Without inotify (a system out of
/// watches) it looks every `poll` instead. `forget` runs first, and may take long: when the file
/// is back afterwards, `action` does not run and the watch starts again.
pub(super) fn watch(
    path: PathBuf,
    poll: Duration,
    misses: u32,
    forget: impl FnMut() + Send + 'static,
    action: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    watch_with(changed, path, poll, misses, forget, action)
}

/// [`watch`], waiting for changes with `changed`.
fn watch_with(
    changed: fn(&Path) -> io::Result<()>,
    path: PathBuf,
    poll: Duration,
    misses: u32,
    mut forget: impl FnMut() + Send + 'static,
    action: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name("program-file".to_owned())
        .spawn(move || {
            loop {
                if let Err(error) = changed(&path) {
                    log::failure("program.notify_failed", &error);
                    let present = || watching::present(&path);
                    watching::wait_until_gone(present, || thread::sleep(poll), misses);
                } else if watching::present(&path)
                    || !watching::confirmed_gone(
                        || watching::present(&path),
                        || thread::sleep(poll),
                        misses,
                    )
                {
                    continue;
                }
                forget();
                // Installed again while its units were looked at: watch the new file.
                if !watching::present(&path) {
                    break;
                }
            }
            action();
        })
        .map(drop)
}

/// Returns when something happened to the file at `path` or to its folder, or at once when there
/// is no file there to watch.
fn changed(path: &Path) -> io::Result<()> {
    // SAFETY: the call takes flags only and returns a descriptor or -1.
    let descriptor = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just opened here and nothing else owns it.
    let events = unsafe { OwnedFd::from_raw_fd(descriptor) };
    // `IN_ATTRIB` is how an unlink of a file that still runs shows: its link count changed.
    let of_the_file = libc::IN_ATTRIB | libc::IN_MOVE_SELF | libc::IN_DELETE_SELF;
    let of_the_folder = libc::IN_MOVE_SELF | libc::IN_DELETE_SELF;
    let folder = path.parent().map(|folder| (folder, of_the_folder));
    for (watched, mask) in std::iter::once((path, of_the_file)).chain(folder) {
        let watched = CString::new(watched.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: the name is NUL-terminated and outlives the call.
        let added = unsafe { libc::inotify_add_watch(events.as_raw_fd(), watched.as_ptr(), mask) };
        if added < 0 {
            let error = io::Error::last_os_error();
            return if error.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(error)
            };
        }
    }
    // A change between the start of the program and the watch would not be reported.
    if !watching::present(path) {
        return Ok(());
    }
    let mut buffer = [0u8; EVENTS_BYTES];
    loop {
        // SAFETY: the buffer is as long as the length given.
        let read =
            unsafe { libc::read(events.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
        if read >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir;
    use std::{fs, sync::mpsc};

    const POLL: Duration = Duration::from_millis(20);
    const QUIET: Duration = Duration::from_millis(300);
    const SOON: Duration = Duration::from_secs(10);

    fn watched(label: &str) -> (PathBuf, PathBuf, mpsc::Receiver<()>) {
        watched_with(changed, |_| {}, label)
    }

    /// A program in a folder of its own, watched with `changed`, with `forget` given its path.
    fn watched_with(
        changed: fn(&Path) -> io::Result<()>,
        mut forget: impl FnMut(&Path) + Send + 'static,
        label: &str,
    ) -> (PathBuf, PathBuf, mpsc::Receiver<()>) {
        let root = scratch_dir(label);
        let folder = root.join("programs");
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("soyeht-engine");
        fs::write(&program, "program").unwrap();
        let (sender, receiver) = mpsc::channel();
        let gone = move || sender.send(()).unwrap();
        let watched = program.clone();
        let forget = move || forget(&watched);
        watch_with(changed, program.clone(), POLL, 3, forget, gone).unwrap();
        // The thread has its watches before anything changes.
        assert!(receiver.recv_timeout(QUIET).is_err());
        (root, program, receiver)
    }

    /// Deletes the program, waits for the watch to say so and removes the folder of the test.
    fn deleted_is_seen(root: &Path, program: &Path, gone: &mpsc::Receiver<()>) {
        fs::remove_file(program).unwrap();
        gone.recv_timeout(SOON).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_program_replaced_in_place_is_still_there_and_its_removal_is_still_seen() {
        let (root, program, gone) = watched("notified-replaced");
        let new = program.with_extension("new");
        fs::write(&new, "upgraded").unwrap();
        fs::rename(&new, &program).unwrap();
        assert!(gone.recv_timeout(QUIET).is_err());
        deleted_is_seen(&root, &program, &gone);
    }

    #[test]
    fn without_inotify_the_program_is_still_seen_to_go_by_looking() {
        let refused = |_: &Path| Err(io::Error::from(io::ErrorKind::OutOfMemory));
        let (root, program, gone) = watched_with(refused, |_| {}, "notified-polled");
        deleted_is_seen(&root, &program, &gone);
    }

    #[test]
    fn a_program_installed_again_while_its_units_are_looked_at_is_watched_again() {
        let mut runs = 0;
        let install_again = move |program: &Path| {
            runs += 1;
            if runs == 1 {
                fs::write(program, "again").unwrap();
            }
        };
        let (root, program, gone) = watched_with(changed, install_again, "notified-back");
        fs::remove_file(&program).unwrap();
        assert!(gone.recv_timeout(QUIET).is_err(), "it is back");
        assert!(program.is_file());
        deleted_is_seen(&root, &program, &gone);
    }

    #[test]
    fn a_folder_moved_away_takes_the_program_with_it() {
        let (root, program, gone) = watched("notified-moved");
        let folder = program.parent().unwrap();
        fs::rename(folder, root.join("trash")).unwrap();
        gone.recv_timeout(SOON).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
