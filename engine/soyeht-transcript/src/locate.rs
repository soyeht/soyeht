//! Finding the record of a session, and only there.

use soyeht_platform::fs::canonicalize;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The longest session id a record is looked up by.
const MAX_SESSION_ID: usize = 64;
/// The most directory entries one lookup reads, so a folder of years of records is bounded.
const MAX_ENTRIES: usize = 20_000;

/// Whether `id` may name a record: letters, digits and dashes only, so it cannot name a path.
pub fn is_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_SESSION_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The record of `session` under `root`: a file `depth` folders down (newest folder name first)
/// whose name `accepts`. Found by the exact name the harness gives it, never by the time it was
/// written or by a title; and read only when, with every link followed, it is inside `root`. A
/// folder that is not there or cannot be read has no record, which the caller reports as such.
pub(crate) fn find(
    root: &Path,
    session: &str,
    depth: usize,
    accepts: impl Fn(&str) -> bool,
) -> Option<PathBuf> {
    if !is_session_id(session) {
        return None;
    }
    let mut budget = MAX_ENTRIES;
    let mut folders = vec![root.to_path_buf()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for folder in &folders {
            next.extend(entries(folder, &mut budget, true));
        }
        folders = next;
    }
    folders.iter().find_map(|folder| {
        entries(folder, &mut budget, false)
            .into_iter()
            .filter(|file| {
                file.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(&accepts)
            })
            .find_map(|file| confined(root, &file))
    })
}

/// The file `relative` inside the folder `session` of `root`, for a harness that keeps one folder
/// per session and names the record inside it the same way each time. Read only when, with every
/// link followed, it is inside `root`.
pub(crate) fn in_session_folder(root: &Path, session: &str, relative: &Path) -> Option<PathBuf> {
    if !is_session_id(session) {
        return None;
    }
    confined(root, &root.join(session).join(relative))
}

/// The folders (or files) of `folder`, newest name first, within the budget of one lookup.
fn entries(folder: &Path, budget: &mut usize, folders: bool) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(*budget)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir() == folders))
        .map(|entry| entry.path())
        .collect();
    *budget = budget.saturating_sub(found.len());
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// `candidate` as a path under `root`, or none: the record is read only when, with every link
/// followed, it is inside the folder the harness keeps its records in.
fn confined(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let (Ok(root), Ok(found)) = (canonicalize(root), canonicalize(candidate)) else {
        return None;
    };
    (found.starts_with(&root) && found.is_file()).then_some(found)
}
