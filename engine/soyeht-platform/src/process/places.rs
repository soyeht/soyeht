//! Where the running processes of this user are from, which is what says a folder is in use.

use std::{io, path::PathBuf};

/// For each process of this user: the file it runs, and the value its environment gave
/// `variable`, when it has one. Read from `/proc`; a process that cannot be read (it ended, or is
/// not to be looked into) adds nothing. Only Linux has this to read: elsewhere there is none.
///
/// # Errors
/// The processes could not be listed, or there are more of them, or a longer environment, than
/// this reads: a use could be missed.
pub fn places_of_own_processes(variable: &str) -> io::Result<Vec<PathBuf>> {
    system::places(variable)
}

#[cfg(target_os = "linux")]
mod system {
    use std::{
        ffi::OsStr,
        fs::{self, File},
        io::{self, Read as _},
        os::unix::ffi::OsStrExt as _,
        path::{Path, PathBuf},
    };

    /// The most entries of `/proc` looked at, and the most bytes read of one environment.
    const MOST_PROCESSES: usize = 1 << 16;
    const MOST_ENVIRONMENT_BYTES: usize = 1 << 20;

    pub(super) fn places(variable: &str) -> io::Result<Vec<PathBuf>> {
        let listed = Path::new("/proc");
        places_in(listed, variable, MOST_PROCESSES, MOST_ENVIRONMENT_BYTES)
    }

    /// [`places`] of the processes listed in `listed`, within the two bounds. Past either one a
    /// use could be missed, so that is an error and not a shorter answer.
    pub(super) fn places_in(
        listed: &Path,
        variable: &str,
        most_entries: usize,
        most_bytes: usize,
    ) -> io::Result<Vec<PathBuf>> {
        let prefix = format!("{variable}=");
        let mut places = Vec::new();
        for (index, entry) in fs::read_dir(listed)?.enumerate() {
            if index == most_entries {
                return Err(past_a_bound("more processes than are looked at"));
            }
            let process = entry?.path();
            let numbered = process
                .file_name()
                .is_some_and(|name| name.as_bytes().iter().all(u8::is_ascii_digit));
            let own = numbered
                && fs::metadata(&process)
                    .is_ok_and(|found| crate::fs::owned_by_current_user(&found));
            if !own {
                continue;
            }
            // ignored: a process that ended, or that hides its file, adds nothing.
            places.extend(fs::read_link(process.join("exe")).ok());
            let environment = process.join("environ");
            places.extend(named(&environment, prefix.as_bytes(), most_bytes)?);
        }
        Ok(places)
    }

    /// The value of the entry of the environment file that starts with `prefix`.
    fn named(environment: &Path, prefix: &[u8], most_bytes: usize) -> io::Result<Option<PathBuf>> {
        let mut bytes = Vec::new();
        // One byte past the bound tells an environment that fits from one that was cut.
        let read = File::open(environment)
            .and_then(|file| file.take(most_bytes as u64 + 1).read_to_end(&mut bytes));
        // A process that ended, or that hides its environment, names nothing.
        if read.is_err() {
            return Ok(None);
        }
        if bytes.len() > most_bytes {
            return Err(past_a_bound("a longer environment than is read"));
        }
        Ok(bytes
            .split(|byte| *byte == 0)
            .find_map(|entry| entry.strip_prefix(prefix))
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(OsStr::from_bytes(value))))
    }

    fn past_a_bound(what: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, what)
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use std::{io, path::PathBuf};

    pub(super) fn places(_variable: &str) -> io::Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::system::places_in;
    use crate::testing::scratch_dir;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn past_either_bound_it_is_an_error_and_not_a_shorter_answer() {
        let listed = scratch_dir("places-bounds");
        for process in ["1", "2"] {
            let folder = listed.join(process);
            fs::create_dir(&folder).unwrap();
            symlink("/a/program", folder.join("exe")).unwrap();
            // Eighteen bytes.
            fs::write(folder.join("environ"), "OTHER=1\0APPDIR=/a\0").unwrap();
        }
        assert_eq!(places_in(&listed, "APPDIR", 2, 18).unwrap().len(), 4);
        assert!(
            places_in(&listed, "APPDIR", 1, 18).is_err(),
            "a process more"
        );
        assert!(places_in(&listed, "APPDIR", 2, 17).is_err(), "a byte more");
        fs::remove_dir_all(&listed).unwrap();
    }
}
