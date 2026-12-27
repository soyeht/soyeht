//! Coordinates system notifications across processes sharing one profile (ADR 0103).
//!
//! Two lock files in the profile's preferences folder keep two windows of the same profile from
//! posting duplicate notifications or notifying from behind while another window is in front.

use soyeht_platform::{
    fs::{FileLock, OpenOptionsPrivateExt as _, ensure_private_dir, try_lock_file},
    log::{self, Failure},
};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

const POSTER_LOCK: &str = "alerts-poster.lock";
/// Two places, since a window can come to the front before the one it covers has let go of its own.
const ACTIVE_LOCKS: [&str; 2] = ["alerts-active-0.lock", "alerts-active-1.lock"];

enum Claim {
    Taken(File),
    Held,
    Fallback,
}

/// Per-profile lock state for notification posting and active-window presence.
pub(crate) struct AlertLocks {
    folder: Option<PathBuf>,
    /// Held from the first notification this process posts until it ends.
    poster: Option<File>,
    /// Held while this process's window is active.
    active: Option<File>,
    /// Failure kinds already logged, so each kind is reported at most once.
    logged: HashSet<String>,
}

impl AlertLocks {
    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            poster: None,
            active: None,
            logged: HashSet::new(),
        }
    }

    /// Records whether this process's window is in front, taking or releasing the active lock.
    pub(crate) fn set_active(&mut self, active: bool) {
        if !active {
            self.active = None;
            return;
        }
        if self.active.is_some() {
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.active = ACTIVE_LOCKS
            .iter()
            .find_map(|name| match self.try_claim(&folder, name) {
                Claim::Taken(file) => Some(file),
                Claim::Held | Claim::Fallback => None,
            });
    }

    /// Whether this process may post now: it holds or claims the poster lock and no other process
    /// holds the active-window lock. Unusable folders and lockless file systems fall back to
    /// posting, matching single-process behavior.
    pub(crate) fn may_post(&mut self) -> bool {
        if self.active.is_some() {
            return false;
        }
        let Some(folder) = self.folder.clone() else {
            return true;
        };
        if self.poster.is_none() {
            match self.try_claim(&folder, POSTER_LOCK) {
                Claim::Taken(file) => self.poster = Some(file),
                Claim::Held => return false,
                Claim::Fallback => return true,
            }
        }
        !ACTIVE_LOCKS
            .iter()
            .any(|name| self.is_held(&folder.join(name)))
    }

    fn try_claim(&mut self, folder: &Path, name: &str) -> Claim {
        let file = match ensure_private_dir(folder)
            .map_err(io::Error::from)
            .and_then(|()| {
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .owner_only()
                    .open_no_follow(&folder.join(name))
            }) {
            Ok(file) => file,
            Err(error) => {
                self.log_once(&error);
                return Claim::Fallback;
            }
        };
        match self.try_lock(&file) {
            Some(true) => Claim::Taken(file),
            Some(false) => Claim::Held,
            None => Claim::Fallback,
        }
    }

    /// Whether another process holds the lock at `path`. Asking does not keep it.
    fn is_held(&mut self, path: &Path) -> bool {
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .open_no_follow(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            Err(error) => {
                self.log_once(&error);
                return false;
            }
        };
        self.try_lock(&file) == Some(false)
    }

    fn try_lock(&mut self, file: &File) -> Option<bool> {
        match try_lock_file(file) {
            Ok(FileLock::Taken) => Some(true),
            Ok(FileLock::Held) => Some(false),
            Ok(FileLock::Unsupported) => {
                self.log_once(&io::Error::from(io::ErrorKind::Unsupported));
                None
            }
            Err(error) => {
                self.log_once(&error);
                None
            }
        }
    }

    fn log_once(&mut self, error: &io::Error) {
        if self.logged.insert(error.failure_kind()) {
            log::failure("desktop.alert_lock_failed", error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("soyeht-alert-locks-{}-{name}", std::process::id()));
            // ignored: a previous run may not have left the folder behind
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // ignored: test cleanup is best-effort
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_one_process_posts_and_the_other_takes_over_on_drop() {
        let dir = TempDir::new("poster");
        let mut first = AlertLocks::new(Some(dir.0.clone()));
        let mut second = AlertLocks::new(Some(dir.0.clone()));
        assert!(first.may_post());
        assert!(!second.may_post());
        assert!(first.may_post());
        drop(first);
        assert!(second.may_post());
    }

    #[test]
    fn nobody_posts_while_another_window_is_in_front() {
        let dir = TempDir::new("active");
        let mut poster = AlertLocks::new(Some(dir.0.clone()));
        let mut other = AlertLocks::new(Some(dir.0.clone()));
        assert!(poster.may_post());
        other.set_active(true);
        assert!(!poster.may_post());
        assert!(!other.may_post());
        other.set_active(false);
        // Probing the active lock does not keep it, so another window can still take it.
        assert!(poster.may_post());
        other.set_active(true);
        assert!(!poster.may_post());
        // The next window comes to the front before this one has let go: it is in front all the same.
        let mut next = AlertLocks::new(Some(dir.0.clone()));
        next.set_active(true);
        other.set_active(false);
        assert!(!poster.may_post());
        next.set_active(false);
        assert!(poster.may_post());
    }

    #[test]
    fn with_no_usable_folder_it_posts_and_logs_each_kind_once() {
        let mut none = AlertLocks::new(None);
        assert!(none.may_post());
        none.set_active(true);
        assert!(none.may_post());

        let dir = TempDir::new("unusable");
        std::fs::create_dir_all(&dir.0).unwrap();
        let file = dir.0.join("not-a-dir");
        std::fs::write(&file, b"").unwrap();
        let mut blocked = AlertLocks::new(Some(file));
        assert!(blocked.may_post());
        assert_eq!(blocked.logged.len(), 1);
        assert!(blocked.may_post());
        assert_eq!(blocked.logged.len(), 1);
    }
}
