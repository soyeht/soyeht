//! Where a harness keeps the files of one session, and what may be taken of them (contract 26,
//! section 6.2). This is the adapter's declaration: the source packs what it lists and nothing
//! else, and the target places only what its own copy of the declaration names, whatever the
//! source says.

use std::path::{Path, PathBuf};

/// One file of a session's folder.
pub(crate) struct SessionFile {
    /// The name inside the session's folder: a plain name, no folder.
    pub(crate) name: &'static str,
    /// The session cannot be resumed without it.
    pub(crate) required: bool,
    /// The file can hold permission grants ("always allow this command"). Grants are decided on
    /// each machine, so such a file is never packed and never placed (section 4).
    pub(crate) grants: bool,
}

/// Fixes what a file says of the folder the session ran in, for the folder it runs in now: `None`
/// when the file is not one that holds it, or cannot be read as it should be (the move then
/// continues from the package).
pub(crate) type Rewrite = fn(&str, &[u8], &str) -> Option<Vec<u8>>;

/// The session files of one harness.
#[derive(Clone)]
pub(crate) struct Layout {
    /// The adapter's name, written in the artifact so each side knows what it holds.
    pub(crate) name: &'static str,
    /// The folder that holds one folder for each session of the harness.
    pub(crate) sessions: PathBuf,
    pub(crate) files: &'static [SessionFile],
    pub(crate) rewrite: Option<Rewrite>,
    /// Whether the version the target's harness reports can read the files a source of the other
    /// version wrote (`source`, `target`). Both are known: an unknown version is never accepted.
    pub(crate) accepts: fn(&str, &str) -> bool,
}

/// The most characters of a session id: the bound of the public protocol (contract 01).
const ID_CHARS: usize = 128;

/// Whether `id` can name a folder: letters, digits, `-` and `_`, so that it is one plain name.
pub(crate) fn is_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_CHARS
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Two versions that are the same text: the one rule that needs no knowledge of how a harness
/// numbers its releases.
pub(crate) fn same_version(source: &str, target: &str) -> bool {
    !source.is_empty() && source == target
}

impl Layout {
    /// The folder of `session`.
    pub(crate) fn folder_of(&self, session: &str) -> PathBuf {
        self.sessions.join(session)
    }

    /// The file of this layout that is called `name`, when it is one that may be carried.
    pub(crate) fn carried(&self, name: &str) -> Option<&SessionFile> {
        self.files
            .iter()
            .find(|file| file.name == name && !file.grants)
    }

    /// Whether the layout can place a session at all: every file the session cannot be resumed
    /// without is one that may travel.
    pub(crate) fn can_carry(&self) -> bool {
        self.files.iter().all(|file| !(file.required && file.grants))
    }

    /// Where a move stages a session before it is in place: beside it, so that the last step is
    /// a rename within one folder.
    pub(crate) fn staging_of(&self, move_id: &str) -> PathBuf {
        self.sessions.join(format!(".soyeht-move-{move_id}"))
    }
}

/// The folder that holds `layout`'s sessions exists, which a harness that ran on this machine
/// has made: the move makes no folder of the harness's own.
pub(crate) fn exists(sessions: &Path) -> bool {
    std::fs::symlink_metadata(sessions).is_ok_and(|found| found.is_dir())
}
