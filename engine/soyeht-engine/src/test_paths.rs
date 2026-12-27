//! Helpers for fixtures that touch paths: absolute paths that never touch the disk, and the
//! removal of a folder that something still has files open in.

use std::{
    fs,
    ops::Deref,
    path::Path,
    path::PathBuf,
    time::{Duration, Instant},
};

/// A folder of its own under the system's temporary folder, named for `purpose` and removed when the
/// value is dropped.
#[cfg(test)]
pub(crate) fn scratch_folder(purpose: &str) -> Folder {
    let path = std::env::temp_dir().join(format!("soyeht-{purpose}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path)
        .unwrap_or_else(|error| panic!("cannot make {}: {error}", path.display()));
    Folder::new(path)
}

/// Writes `body` to `path` as a program a test may run.
#[cfg(all(test, unix))]
pub(crate) fn write_program(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::write(path, body)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("cannot allow {}: {error}", path.display()));
}

/// [`soyeht_platform::testing::rooted`] as text.
pub(crate) fn rooted_text(path: &str) -> String {
    soyeht_platform::testing::rooted(path)
        .to_string_lossy()
        .into_owned()
}

/// Drops `open` (a core, a store: whatever keeps files in `folder` open), then removes the
/// folder. Windows refuses to remove a folder with open files.
///
/// The first core a process opens starts a thread that writes the remembered launch `PATH` into
/// its data folder once the login shell has answered, which on a busy host can be as the test
/// ends. A file that lands while the folder is being removed makes the removal fail with
/// "directory not empty", so the removal is tried again until the writer is done.
pub(crate) fn remove_after<T>(open: T, folder: impl AsRef<Path>) {
    drop(open);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match fs::remove_dir_all(folder.as_ref()) {
            Ok(()) => return,
            // Windows removes no open file, and a test can hold its core longer than its folder: what
            // stays is left to the system's cleanup of its temporary folder.
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(32) => return,
            Err(error) if Instant::now() < deadline => {
                assert!(
                    error.kind() == std::io::ErrorKind::DirectoryNotEmpty,
                    "cannot remove {}: {error}",
                    folder.as_ref().display()
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("cannot remove {}: {error}", folder.as_ref().display()),
        }
    }
}

/// A folder that is removed, as [`remove_after`] does, when it is dropped. A fixture declares it
/// after the core or store that keeps files open in it: fields drop in the order they are
/// declared, so that one is dropped first.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Deref for Folder {
    type Target = PathBuf;

    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // The test has failed already; its folder is removed if it can be, and a second
            // panic here would end the run instead of reporting the first.
            drop(fs::remove_dir_all(&self.0));
        } else {
            remove_after((), &self.0);
        }
    }
}
