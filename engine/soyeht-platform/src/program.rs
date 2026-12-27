//! A program that ends when its own file is gone, or starts again in place when its file is
//! replaced, on macOS and Linux.
//!
//! The registration of a background program names the file it starts. When the person drags the
//! app to the Trash, or removes the package, the system stops restarting the program, but one
//! that already runs keeps running from the file's open inode for ever. [`on_gone`] watches the
//! path the process was started from and calls its action once the path has stayed missing for a
//! while, so the program can end itself (ADR 0130). On Linux it first removes the login units
//! that name the missing program ([`unit`], ADR 0121); a Mac's launch agent stays, inert.
//!
//! [`on_replaced`] is the sibling for an update in place: when a newer version is installed over
//! the running one, the engine stops in order and calls [`replace_self`] to start the new program
//! with the same process id, arguments and environment (ADR 0130). The supervisor never calls
//! [`on_replaced`]; it keeps running its old program so terminals are not lost (ADR 0122).
//!
//! A path that is missing for a moment is not gone: an update that replaces the folder, or a
//! build that writes the file again, must not end a supervisor that holds the person's terminals.
//! The path must be missing at [`MISSES`] checks in a row, [`POLL`] apart. Only a missing path
//! counts; a file that cannot be read for another reason is taken to be there. A replacement
//! likewise counts only when the path holds the same other file (by device, inode, length and
//! modification time) at [`MISSES`] checks in a row, [`POLL`] apart.
//!
//! The Mac looks every [`POLL`]. Linux waits for the kernel to report a change (`inotify`) and
//! looks only then.
//!
//! **Windows does not watch.** [`on_gone`] and [`on_replaced`] have the same shape there, return
//! `Ok(())` and spawn nothing. The Windows installer renames the programs of a running install to
//! `.old`, ends the engine itself, and writes the new ones afterwards (ADR 0123), so the program's
//! path is missing for a while during an upgrade, and ending then would lose the person's
//! terminals with nothing to bring the program back.

#[cfg(target_os = "linux")]
mod notified;
pub mod unit;

/// The exit status of a program that ends because its own file is gone (`EX_UNAVAILABLE`). The
/// Linux units name it in `RestartPreventExitStatus=`, so the service manager does not start the
/// missing program again (ADR 0121).
pub const GONE_EXIT_STATUS: u8 = 69;

/// Why a program of the app is to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The person or the system asked.
    Asked,
    /// The file the process runs from is gone.
    ProgramGone,
    /// The file the process runs from was replaced by another file.
    ProgramReplaced,
}

impl Stop {
    /// The status a program that stops for this reason leaves with.
    pub const fn exit_status(self) -> u8 {
        match self {
            Self::Asked => 0,
            Self::ProgramGone => GONE_EXIT_STATUS,
            // Non-zero and not `GONE_EXIT_STATUS`, so the service manager restarts it if exec fails.
            Self::ProgramReplaced => 1,
        }
    }
}

/// What a run ends with, from why it ended and how stopping went. A program that is gone or
/// replaced stops for that reason whatever stopping met, which `note` is told: a gone program
/// must leave with [`GONE_EXIT_STATUS`], and a replaced engine must still start its new program.
///
/// # Errors
/// The failure of stopping, or else that of the run, unless the program is gone or replaced.
pub fn after_stopping<E>(
    ended: Result<Stop, E>,
    stopped: Result<(), E>,
    note: impl FnOnce(E),
) -> Result<Stop, E> {
    match ended {
        Ok(why @ (Stop::ProgramGone | Stop::ProgramReplaced)) => {
            if let Err(error) = stopped {
                note(error);
            }
            Ok(why)
        }
        ended => stopped.and(ended),
    }
}

/// The file at `program`, a path the system gives for a running program. Linux marks the path of
/// a file that was removed or replaced; the file meant is the one at the path, if there is one.
#[cfg(any(target_os = "linux", target_os = "android", all(test, unix)))]
pub(crate) fn at_its_path(program: &std::path::Path) -> &std::path::Path {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    let bytes = program.as_os_str().as_bytes();
    let live = bytes.strip_suffix(b" (deleted)").unwrap_or(bytes);
    std::path::Path::new(OsStr::from_bytes(live))
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
mod watching {
    use std::{io, path::Path, time::Duration};

    /// How long to wait between two looks at the file.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) const POLL: Duration = Duration::from_secs(10);
    /// How many looks in a row must find nothing before the file is gone.
    pub(super) const MISSES: u32 = 3;

    /// Whether anything is at `path`: false only when the system says there is nothing.
    pub(super) fn present(path: &Path) -> bool {
        !matches!(std::fs::metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
    }

    /// Returns after `misses` calls of `present` in a row said no, waiting with `pause` before each.
    pub(super) fn wait_until_gone(
        mut present: impl FnMut() -> bool,
        mut pause: impl FnMut(),
        misses: u32,
    ) {
        let mut missing = 0;
        while missing < misses {
            pause();
            missing = if present() { 0 } else { missing + 1 };
        }
    }

    /// Whether `present` says no `misses` calls in a row, waiting with `pause` before each: false
    /// as soon as one says yes.
    #[cfg(any(test, target_os = "linux"))]
    pub(super) fn confirmed_gone(
        mut present: impl FnMut() -> bool,
        mut pause: impl FnMut(),
        misses: u32,
    ) -> bool {
        (0..misses).all(|_| {
            pause();
            !present()
        })
    }

    /// What identifies a file at a path: a different value means another file or one still
    /// changing.
    #[cfg(unix)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Identity {
        device: u64,
        inode: u64,
        length: u64,
        modified_secs: i64,
        modified_nanos: i64,
    }

    /// Reads the identity of the file at `path`.
    #[cfg(unix)]
    pub(super) fn identity(path: &Path) -> io::Result<Identity> {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::metadata(path)?;
        Ok(Identity {
            device: meta.dev(),
            inode: meta.ino(),
            length: meta.len(),
            modified_secs: meta.mtime(),
            modified_nanos: meta.mtime_nsec(),
        })
    }

    /// The identity of the file at `path`, or `None` when it is missing or cannot be read.
    #[cfg(unix)]
    pub(super) fn current_identity(path: &Path) -> Option<Identity> {
        // ignored: a missing or unreadable path is not a replacement.
        identity(path).ok()
    }

    /// Whether `current` yields the same identity other than `initial` `misses` looks in a row,
    /// waiting with `pause` before each. Returns false as soon as a look finds `initial` or
    /// nothing; always calls `pause` at least once when `misses > 0`.
    #[cfg(unix)]
    pub(super) fn confirmed_replaced(
        initial: Identity,
        mut current: impl FnMut() -> Option<Identity>,
        mut pause: impl FnMut(),
        misses: u32,
    ) -> bool {
        let mut candidate = None;
        let mut seen = 0;
        while seen < misses {
            pause();
            match current() {
                Some(now) if now != initial => {
                    if candidate == Some(now) {
                        seen += 1;
                    } else {
                        candidate = Some(now);
                        seen = 1;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// Returns once `current` has yielded the same identity other than `initial` `misses` looks
    /// in a row, waiting with `pause` before each.
    #[cfg(unix)]
    pub(super) fn wait_until_replaced(
        initial: Identity,
        mut current: impl FnMut() -> Option<Identity>,
        mut pause: impl FnMut(),
        misses: u32,
    ) {
        while !confirmed_replaced(initial, &mut current, &mut pause, misses) {}
    }

    /// Starts a thread that runs `action` once `path` has been missing `misses` looks in a row.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn watch(
        path: std::path::PathBuf,
        poll: Duration,
        misses: u32,
        action: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        std::thread::Builder::new()
            .name("program-file".to_owned())
            .spawn(move || {
                wait_until_gone(|| present(&path), || std::thread::sleep(poll), misses);
                action();
            })
            .map(drop)
    }

    /// Starts a thread that runs `action` once `path` holds the same other file `misses` looks
    /// in a row, `poll` apart.
    #[cfg(any(all(test, unix), target_os = "macos"))]
    pub(crate) fn watch_replaced(
        path: std::path::PathBuf,
        poll: Duration,
        misses: u32,
        action: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let initial = identity(&path)?;
        std::thread::Builder::new()
            .name("program-replaced".to_owned())
            .spawn(move || {
                wait_until_replaced(
                    initial,
                    || current_identity(&path),
                    || std::thread::sleep(poll),
                    misses,
                );
                action();
            })
            .map(drop)
    }
}

#[cfg(test)]
pub(crate) use watching::watch;
#[cfg(all(test, unix))]
pub(crate) use watching::watch_replaced;

/// Starts a thread that runs `action` once, when the file this process was started from is gone.
/// The path is read now, so a later move of the file does not change what is watched. An error
/// means the path could not be read or the thread not started; the program then runs as before.
/// On Windows this does nothing and returns `Ok(())`, and `action` is dropped without running.
pub fn on_gone(action: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        watching::watch(
            std::env::current_exe()?,
            watching::POLL,
            watching::MISSES,
            action,
        )
    }
    #[cfg(target_os = "linux")]
    {
        // A file removed before this line is watched at its path all the same, and is gone.
        let program = at_its_path(&std::env::current_exe()?).to_path_buf();
        let gone = program.clone();
        notified::watch(
            program,
            watching::POLL,
            watching::MISSES,
            move || unit::forget_gone(&gone),
            action,
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        drop(action);
        Ok(())
    }
}

/// Starts a thread that runs `action` once, when the file this process was started from has been
/// replaced by another file (ADR 0130). Used by the engine only; the supervisor keeps running its
/// old program. On Windows this does nothing because the installer ends the engine itself
/// (ADR 0123).
pub fn on_replaced(action: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        watching::watch_replaced(
            std::env::current_exe()?,
            watching::POLL,
            watching::MISSES,
            action,
        )
    }
    #[cfg(target_os = "linux")]
    {
        let program = at_its_path(&std::env::current_exe()?).to_path_buf();
        notified::watch_replaced(program, watching::POLL, watching::MISSES, action)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        // On Windows the installer ends the engine itself (ADR 0123).
        drop(action);
        Ok(())
    }
}

/// Replaces this process in place with the program at the path it was started from, keeping its
/// arguments, environment and process id. Returns only on failure.
pub fn replace_self() -> std::io::Error {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        let program = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => return error,
        };
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let program = at_its_path(&program).to_path_buf();
        let mut command = std::process::Command::new(program);
        command.args(std::env::args_os().skip(1));
        command.exec()
    }
    #[cfg(not(unix))]
    {
        std::io::Error::from(std::io::ErrorKind::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::watch;
    use super::watching::{MISSES, confirmed_gone, present, wait_until_gone};
    use super::{Stop, after_stopping};
    use std::cell::Cell;
    use std::time::Duration;

    /// A file that is looked at once per answer in `answers`, then reads as gone for good.
    fn looks(answers: &[bool]) -> (usize, usize) {
        let looked = Cell::new(0);
        let paused = Cell::new(0);
        wait_until_gone(
            || {
                let answer = answers.get(looked.get()).copied().unwrap_or(false);
                looked.set(looked.get() + 1);
                answer
            },
            || paused.set(paused.get() + 1),
            MISSES,
        );
        (looked.get(), paused.get())
    }

    #[cfg(unix)]
    #[test]
    fn a_path_the_system_calls_deleted_is_the_file_at_that_path() {
        let file = std::path::Path::new("/opt/next/soyeht-engine");
        assert_eq!(super::at_its_path(file), file);
        let marked = std::path::Path::new("/opt/next/soyeht-engine (deleted)");
        assert_eq!(super::at_its_path(marked), file);
    }

    #[test]
    fn each_reason_to_stop_has_its_status() {
        assert_eq!(Stop::Asked.exit_status(), 0);
        assert_eq!(Stop::ProgramGone.exit_status(), super::GONE_EXIT_STATUS);
        let replaced = Stop::ProgramReplaced.exit_status();
        assert_ne!(replaced, 0);
        assert_ne!(replaced, super::GONE_EXIT_STATUS);
    }

    #[test]
    fn a_program_that_is_gone_stops_for_that_reason_even_when_stopping_failed() {
        for why in [Stop::ProgramGone, Stop::ProgramReplaced] {
            let mut noted = Vec::new();
            let ended = after_stopping(Ok(why), Err("socket"), |e| noted.push(e));
            assert_eq!(ended, Ok(why));
            assert_eq!(noted, ["socket"]);
        }
    }

    #[test]
    fn any_other_end_reports_the_failure_of_stopping_first() {
        let end = |ended, stopped| after_stopping(ended, stopped, |_| {});
        assert_eq!(end(Ok(Stop::Asked), Ok(())), Ok(Stop::Asked));
        assert_eq!(end(Ok(Stop::Asked), Err("socket")), Err("socket"));
        assert_eq!(end(Err("run"), Ok(())), Err("run"));
        assert_eq!(end(Err("run"), Err("socket")), Err("socket"));
    }

    #[test]
    fn a_file_that_is_there_is_never_gone() {
        let file = std::env::current_exe().unwrap();
        assert!(present(&file));
        assert!(present(file.parent().unwrap()));
    }

    #[test]
    fn a_missing_path_is_gone_and_one_that_cannot_be_read_is_not() {
        let folder = std::env::temp_dir().join(format!("next-program-{}", std::process::id()));
        assert!(!present(&folder.join("soyeht-engine")));
        #[cfg(unix)]
        {
            // A name inside a regular file is not "not found" but "not a directory".
            let file = std::env::current_exe().unwrap();
            assert!(present(&file.join("soyeht-engine")));
        }
    }

    #[test]
    fn the_watch_runs_its_action_when_the_file_is_deleted_and_not_before() {
        let folder =
            std::env::temp_dir().join(format!("next-program-watch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("soyeht-engine");
        std::fs::write(&file, b"program").unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        watch(file.clone(), Duration::from_millis(20), 3, move || {
            sender.send(()).unwrap();
        })
        .unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(300)).is_err());
        std::fs::remove_file(&file).unwrap();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn three_misses_in_a_row_make_the_file_gone_and_each_look_waits_first() {
        assert_eq!(looks(&[]), (3, 3));
    }

    #[test]
    fn a_file_seen_again_while_it_is_confirmed_is_not_gone() {
        let mut looks = [false, true].into_iter();
        assert!(!confirmed_gone(|| looks.next().unwrap(), || {}, MISSES));
        assert!(confirmed_gone(|| false, || {}, MISSES));
    }

    #[test]
    fn a_file_that_comes_back_starts_the_count_again() {
        // Missing twice, back, then gone: an update that replaced the folder slowly.
        assert_eq!(looks(&[false, false, true]), (6, 6));
    }

    #[cfg(unix)]
    #[test]
    fn replacement_watch_sees_rename_waits_for_writes_and_ignores_same_identity() {
        use super::watch_replaced;
        use crate::testing::scratch_dir;
        use std::{fs, sync::mpsc};

        let root = scratch_dir("replaced");
        let file = root.join("soyeht-engine");
        fs::write(&file, b"v1").unwrap();
        let (tx, rx) = mpsc::channel();
        watch_replaced(file.clone(), Duration::from_millis(50), 3, move || {
            tx.send(()).unwrap();
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        // Touched back to the same identity (same inode, length and mtime) is nothing.
        let mtime = fs::metadata(&file).unwrap().modified().unwrap();
        let handle = fs::OpenOptions::new().write(true).open(&file).unwrap();
        handle.set_len(10).unwrap();
        handle.set_len(2).unwrap();
        handle.set_modified(mtime).unwrap();
        drop(handle);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        // Replaced by rename, then still being written: not seen until writes stop.
        let staged = root.join("soyeht-engine.new");
        fs::write(&staged, b"v2").unwrap();
        fs::rename(&staged, &file).unwrap();
        for step in 0..12usize {
            fs::write(&file, vec![b'x'; step + 3]).unwrap();
            assert!(rx.try_recv().is_err(), "must not fire while still changing");
            std::thread::sleep(Duration::from_millis(15));
        }
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replacement_count_resets_when_file_changes_disappears_or_returns_to_initial() {
        use super::watching::{confirmed_replaced, identity, wait_until_replaced};
        use crate::testing::scratch_dir;

        let root = scratch_dir("replaced-count");
        let (a, b, c) = (root.join("a"), root.join("b"), root.join("c"));
        std::fs::write(&a, "old").unwrap();
        std::fs::write(&b, "half").unwrap();
        std::fs::write(&c, "the whole new one").unwrap();
        let (first, partial, whole) = (
            identity(&a).unwrap(),
            identity(&b).unwrap(),
            identity(&c).unwrap(),
        );
        // Touched back to initial, or missing for good, is not replaced.
        let mut back = [Some(partial), Some(partial), Some(first)].into_iter();
        assert!(!confirmed_replaced(
            first,
            || back.next().unwrap(),
            || {},
            3
        ));
        assert!(!confirmed_replaced(first, || None, || {}, 3));
        // Still being written (partial -> whole), then missing, then still (whole x 3): 6 looks total.
        let seq = [
            Some(partial),
            Some(whole),
            None,
            Some(whole),
            Some(whole),
            Some(whole),
        ];
        let idx = Cell::new(0);
        wait_until_replaced(
            first,
            || {
                let v = seq[idx.get()];
                idx.set(idx.get() + 1);
                v
            },
            || {},
            3,
        );
        assert_eq!(idx.get(), 6);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
