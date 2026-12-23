//! Where the running processes of this user are from, which is what says a folder is in use.

use std::{io, path::PathBuf};

/// For each process of this user: the file it runs, and the value its environment gave
/// `variable`, when it has one. Read from `/proc`; a process that cannot be read (it ended, or is
/// not to be looked into) adds nothing. Only Linux has this to read: elsewhere there is none.
///
/// # Errors
/// The processes could not be listed.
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
    const MOST_ENVIRONMENT_BYTES: u64 = 1 << 20;

    pub(super) fn places(variable: &str) -> io::Result<Vec<PathBuf>> {
        let prefix = format!("{variable}=");
        let mut places = Vec::new();
        for entry in fs::read_dir("/proc")?.take(MOST_PROCESSES) {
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
            places.extend(named(&process.join("environ"), prefix.as_bytes()));
        }
        Ok(places)
    }

    /// The value of the entry of the environment file that starts with `prefix`.
    fn named(environment: &Path, prefix: &[u8]) -> Option<PathBuf> {
        let mut bytes = Vec::new();
        File::open(environment)
            .and_then(|file| file.take(MOST_ENVIRONMENT_BYTES).read_to_end(&mut bytes))
            // ignored: a process that ended, or that hides its environment, names nothing.
            .ok()?;
        bytes
            .split(|byte| *byte == 0)
            .find_map(|entry| entry.strip_prefix(prefix))
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(OsStr::from_bytes(value)))
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use std::{io, path::PathBuf};

    pub(super) fn places(_variable: &str) -> io::Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }
}
