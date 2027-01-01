//! Which windows of a data directory are open: each holds the exclusive lock of a file of its
//! own, named by its process id, in the folder the caller names (`client_policy`'s
//! `WINDOW_MARKS_FOLDER`, contract 13, section 7), for as long as it runs. The system drops the
//! lock when the process ends, however it ends, so a file left by a crash counts for nothing. The
//! Mac app writes the same files from Swift (`WindowMark`).

use super::{
    FileLock, OpenOptionsPrivateExt as _, WriteMode, ensure_private_dir, stage_replacement,
    try_lock_file,
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use crate::process::inspect::executable_of;

/// How many times a window tries for the lock of its file, which a look at the open windows
/// holds for an instant.
const CLAIM_TRIES: u32 = 100;
const CLAIM_PAUSE: Duration = Duration::from_millis(10);

/// Marks the window of process `process` as open in `marks`, until the returned file is closed.
/// The files that ended windows left are removed.
///
/// # Errors
/// What keeps the folder from being made private or the file from being locked.
pub fn announce_window(marks: &Path, process: u32) -> io::Result<File> {
    announce_window_with(marks, process, || {})
}

fn announce_window_with(
    marks: &Path,
    process: u32,
    before_commit: impl FnOnce(),
) -> io::Result<File> {
    ensure_private_dir(marks).map_err(io::Error::from)?;
    // Where nothing can be asked of a lock, only the file of an id no process has is removed.
    for (_, path) in others(marks, process, None)?.closed {
        match fs::remove_file(path) {
            Ok(()) => {}
            // Another window that is starting removed it.
            Err(error) if vanished(&error) => {}
            Err(error) => return Err(error),
        }
    }
    // Under its name the file is always locked: another window takes one that is not for a leftover.
    let staged = stage_replacement(&marks.join(process.to_string()), &[], WriteMode::OwnerOnly)?;
    claim(staged.file())?;
    before_commit();
    staged.commit()
}

/// Whether a mark file is gone: removed, or on Windows removed while somebody has it open.
fn vanished(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    )
}

/// Takes the lock of a window's own file.
fn claim(file: &File) -> io::Result<()> {
    for _ in 0..CLAIM_TRIES {
        if try_lock_file(file)? != FileLock::Held {
            return Ok(());
        }
        thread::sleep(CLAIM_PAUSE);
    }
    Err(io::ErrorKind::WouldBlock.into())
}

/// The process ids of the open windows marked in `marks`, other than the window of process
/// `except`. `programs` are the names of the window programs, which decide where the file system
/// has no locks.
///
/// # Errors
/// What keeps the folder or a file in it from being read.
pub fn open_windows(marks: &Path, except: u32, programs: &[&str]) -> io::Result<Vec<u32>> {
    let mut open = others(marks, except, Some(programs))?.open;
    open.sort_unstable();
    Ok(open)
}

/// Whether the window of process `process` is open, by what a try at its lock came to. A file
/// system with no locks cannot be asked, so the id is: a window is open while one of `programs`,
/// or with none named any program, runs under it.
fn is_open(
    lock: FileLock,
    process: u32,
    programs: Option<&[&str]>,
    executable: impl FnOnce(u32) -> Option<String>,
) -> bool {
    match lock {
        FileLock::Held => true,
        FileLock::Taken => false,
        FileLock::Unsupported => executable(process)
            .is_some_and(|path| programs.is_none_or(|names| is_one_of(&path, names))),
    }
}

/// Whether the program at `path` is one of `names`, whatever the case and with or without
/// Windows' `.exe` or the ` (deleted)` Linux adds to the path of a file that was replaced.
fn is_one_of(path: &str, names: &[&str]) -> bool {
    let path = path.strip_suffix(" (deleted)").unwrap_or(path);
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_ascii_lowercase())
        .is_some_and(|name| {
            let name = name.strip_suffix(".exe").unwrap_or(&name);
            names.iter().any(|wanted| wanted.eq_ignore_ascii_case(name))
        })
}

struct Windows {
    open: Vec<u32>,
    closed: Vec<(u32, PathBuf)>,
}

fn others(marks: &Path, except: u32, programs: Option<&[&str]>) -> io::Result<Windows> {
    let mut windows = Windows {
        open: Vec::new(),
        closed: Vec::new(),
    };
    let entries = match fs::read_dir(marks) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(windows),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        let process = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.parse::<u32>().ok());
        let Some(process) = process.filter(|process| *process != except) else {
            continue;
        };
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .open_no_follow(&path)
        {
            Ok(file) => file,
            Err(error) if vanished(&error) => continue,
            Err(error) => return Err(error),
        };
        if is_open(try_lock_file(&file)?, process, programs, executable_of) {
            windows.open.push(process);
        } else {
            windows.closed.push((process, path));
        }
    }
    Ok(windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_open_while_its_file_is_held_and_a_crashed_one_is_cleared() {
        let marks = std::env::temp_dir().join(format!("next-windows-{}", std::process::id()));
        let _ = fs::remove_dir_all(&marks);
        assert!(open_windows(&marks, 0, &[]).unwrap().is_empty());
        let first = announce_window(&marks, 7).unwrap();
        let second = announce_window(&marks, 9).unwrap();
        assert_eq!(open_windows(&marks, 0, &[]).unwrap(), [7, 9]);
        assert_eq!(open_windows(&marks, 7, &[]).unwrap(), [9]);
        drop(second);
        assert_eq!(open_windows(&marks, 0, &[]).unwrap(), [7]);
        let third = announce_window(&marks, 11).unwrap();
        assert!(!marks.join("9").exists());
        drop((first, third));
        fs::remove_dir_all(&marks).unwrap();
    }

    #[test]
    fn a_window_whose_file_a_look_holds_for_an_instant_still_marks_it() {
        let marks = std::env::temp_dir().join(format!("next-claim-{}", std::process::id()));
        let _ = fs::remove_dir_all(&marks);
        ensure_private_dir(&marks).unwrap();
        let looking = fs::File::create(marks.join("7")).unwrap();
        assert_eq!(try_lock_file(&looking).unwrap(), FileLock::Taken);
        let look = thread::spawn(move || {
            thread::sleep(5 * CLAIM_PAUSE);
            drop(looking);
        });
        let window = announce_window(&marks, 7).unwrap();
        look.join().unwrap();
        assert_eq!(open_windows(&marks, 0, &[]).unwrap(), [7]);
        drop(window);
        fs::remove_dir_all(&marks).unwrap();
    }

    #[test]
    fn with_no_locks_a_window_is_open_while_a_window_program_has_its_id() {
        const PROGRAMS: [&str; 2] = ["soyeht-desktop", "Soyeht Next"];
        let open = |lock, path: Option<&str>| {
            is_open(lock, 7, Some(&PROGRAMS), |_| path.map(str::to_owned))
        };
        let unlocked = FileLock::Unsupported;
        for window in [
            "/usr/lib/soyeht/soyeht-desktop",
            "/usr/lib/soyeht/soyeht-desktop (deleted)",
            "/programs/Soyeht-Desktop.EXE",
            "/Applications/A.app/Contents/MacOS/Soyeht Next",
        ] {
            assert!(open(unlocked, Some(window)), "{window}");
        }
        // The id of an ended window can be the command's own, the engine's or anyone's.
        for other in [
            "/usr/bin/soyeht",
            "/usr/lib/soyeht/soyeht-engine",
            "/usr/bin/vim",
        ] {
            assert!(!open(unlocked, Some(other)), "{other}");
        }
        assert!(!open(unlocked, None));
        assert!(open(FileLock::Held, None));
        assert!(!open(
            FileLock::Taken,
            Some("/usr/lib/soyeht/soyeht-desktop")
        ));
        // A starting window removes no file whose id a process still has.
        assert!(is_open(unlocked, 7, None, |_| Some(
            "/usr/bin/vim".to_owned()
        )));
    }

    #[test]
    fn concurrent_announce_never_sees_a_new_mark_unlocked() {
        let marks = crate::testing::scratch_dir("concurrent-mark");
        let mut peer = None;
        let first = announce_window_with(&marks, 100, || {
            peer = Some(announce_window(&marks, 200).unwrap());
        })
        .unwrap();
        assert_eq!(open_windows(&marks, 0, &[]).unwrap(), [100, 200]);
        drop((first, peer));
        fs::remove_dir_all(&marks).unwrap();
    }

    #[test]
    fn unopenable_and_vanished_marks_do_not_fail_scan_or_announce() {
        let marks = crate::testing::scratch_dir("vanished-mark");
        ensure_private_dir(&marks).unwrap();
        let stale = marks.join("50");
        fs::write(&stale, "").unwrap();
        let mut permissions = fs::metadata(&stale).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&stale, permissions.clone()).unwrap();
        assert!(open_windows(&marks, 0, &[]).unwrap().is_empty());
        let window = announce_window(&marks, 7).unwrap();
        assert_eq!(open_windows(&marks, 0, &[]).unwrap(), [7]);
        drop(window);
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        // ignored: on Unix as root the stale mark was already removed by announce_window.
        let _ = fs::set_permissions(&stale, permissions);
        fs::remove_dir_all(&marks).unwrap();
    }
}
