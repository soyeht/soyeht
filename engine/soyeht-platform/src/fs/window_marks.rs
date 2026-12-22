//! Which windows of a data directory are open: each holds the lock of a file of its own, named by
//! its process id, for as long as it runs. The system drops the lock when the process ends, however
//! it ends, so a file left by a crash counts for nothing.

use super::{FileLock, OpenOptionsPrivateExt as _, ensure_private_dir, try_lock_file};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

/// The folder of a data directory that holds one file for each window.
const FOLDER: &str = "windows";
const SUFFIX: &str = ".lock";

/// Marks the window of process `process` as open on `directory`, until the returned file is
/// closed. The files that ended windows left are removed.
///
/// # Errors
/// What keeps the folder from being made private or the file from being locked.
pub fn announce_window(directory: &Path, process: u32) -> io::Result<File> {
    let folder = directory.join(FOLDER);
    ensure_private_dir(&folder).map_err(io::Error::from)?;
    for (_, path) in others(directory, process)?.closed {
        match fs::remove_file(path) {
            Ok(()) => {}
            // Another window that is starting removed it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .owner_only()
        .open_no_follow(&folder.join(format!("{process}{SUFFIX}")))?;
    try_lock_file(&file)?;
    Ok(file)
}

/// The process ids of the open windows of `directory` other than the window of process `except`.
///
/// # Errors
/// What keeps the folder or a file in it from being read.
pub fn open_windows(directory: &Path, except: u32) -> io::Result<Vec<u32>> {
    let mut open = others(directory, except)?.open;
    open.sort_unstable();
    Ok(open)
}

struct Windows {
    open: Vec<u32>,
    closed: Vec<(u32, PathBuf)>,
}

fn others(directory: &Path, except: u32) -> io::Result<Windows> {
    let mut windows = Windows {
        open: Vec::new(),
        closed: Vec::new(),
    };
    let entries = match fs::read_dir(directory.join(FOLDER)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(windows),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        let process = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(SUFFIX))
            .and_then(|id| id.parse::<u32>().ok());
        let Some(process) = process.filter(|process| *process != except) else {
            continue;
        };
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .open_no_follow(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if try_lock_file(&file)? == FileLock::Held {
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
        let directory = std::env::temp_dir().join(format!("next-windows-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        assert!(open_windows(&directory, 0).unwrap().is_empty());
        let first = announce_window(&directory, 7).unwrap();
        let second = announce_window(&directory, 9).unwrap();
        assert_eq!(open_windows(&directory, 0).unwrap(), [7, 9]);
        assert_eq!(open_windows(&directory, 7).unwrap(), [9]);
        drop(second);
        assert_eq!(open_windows(&directory, 0).unwrap(), [7]);
        let third = announce_window(&directory, 11).unwrap();
        assert!(!directory.join(FOLDER).join("9.lock").exists());
        drop((first, third));
        fs::remove_dir_all(&directory).unwrap();
    }
}
