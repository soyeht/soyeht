//! Finding the record of a session, and only there.

use soyeht_platform::fs::canonicalize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The longest session id a record is looked up by.
const MAX_SESSION_ID: usize = 64;
/// The most directory entries one lookup reads, so a folder of years of records is bounded.
const MAX_ENTRIES: usize = 20_000;

/// Whether `id` may name a record: letters, digits, dashes and underscores only, so it cannot name
/// a path (and can stand in a request path).
pub fn is_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_SESSION_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The record of `session` under `root`: a file `depth` folders down (newest folder name first)
/// whose name `accepts`. Found by the exact name the harness gives it, never by the time it was
/// written or by a title; and read only when, with every link followed, it is inside `root`.
/// A folder that is not there has no record (`Ok(None)`: the harness has not written one); one
/// that cannot be read is an error, which the caller reports as an unreadable record.
pub(crate) fn find(
    root: &Path,
    session: &str,
    depth: usize,
    accepts: impl Fn(&str) -> bool,
) -> io::Result<Option<PathBuf>> {
    if !is_session_id(session) {
        return Ok(None);
    }
    let mut budget = MAX_ENTRIES;
    for folder in folders(root, depth, &mut budget)? {
        let files = entries(&folder, &mut budget, false)?;
        let named = files.into_iter().filter(|file| {
            file.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(&accepts)
        });
        if let Some(found) = named.into_iter().find_map(|file| confined(root, &file)) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// [`find`] for a harness that names the record `name` in a folder `depth` below `root`: the file
/// is joined, not searched for among its neighbours.
pub(crate) fn find_exact(
    root: &Path,
    session: &str,
    depth: usize,
    name: &str,
) -> io::Result<Option<PathBuf>> {
    if !is_session_id(session) {
        return Ok(None);
    }
    let mut budget = MAX_ENTRIES;
    Ok(folders(root, depth, &mut budget)?
        .iter()
        .find_map(|folder| confined(root, &folder.join(name))))
}

/// The folders `depth` levels below `root`, newest name first at each level.
fn folders(root: &Path, depth: usize, budget: &mut usize) -> io::Result<Vec<PathBuf>> {
    let mut folders = vec![root.to_path_buf()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for folder in &folders {
            next.extend(entries(folder, budget, true)?);
        }
        folders = next;
    }
    Ok(folders)
}

/// The file `relative` inside the folder `session` of `root`, for a harness that keeps one folder
/// per session and names the record inside it the same way each time. Read only when, with every
/// link followed, it is inside `root`. A folder that is not there has no record (`Ok(None)`); one
/// that cannot be read is an error.
pub(crate) fn in_session_folder(
    root: &Path,
    session: &str,
    relative: &Path,
) -> io::Result<Option<PathBuf>> {
    if !is_session_id(session) {
        return Ok(None);
    }
    let Some(root) = existing_canonical(root)? else {
        return Ok(None);
    };
    let Some(found) = existing_canonical(&root.join(session).join(relative))? else {
        return Ok(None);
    };
    Ok((found.starts_with(&root) && found.is_file()).then_some(found))
}

fn existing_canonical(path: &Path) -> io::Result<Option<PathBuf>> {
    match canonicalize(path) {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The folders (or files) of `folder`, newest name first, within the budget of one lookup. A
/// folder that is not there has none; one that cannot be read is an error.
fn entries(folder: &Path, budget: &mut usize, folders: bool) -> io::Result<Vec<PathBuf>> {
    let listing = match fs::read_dir(folder) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in listing.take(*budget) {
        let entry = entry?;
        if entry.file_type().is_ok_and(|kind| kind.is_dir() == folders) {
            found.push(entry.path());
        }
    }
    *budget = budget.saturating_sub(found.len());
    found.sort_by(|a, b| b.cmp(a));
    Ok(found)
}

/// `candidate` as a path under `root`, or none: the record is read only when, with every link
/// followed, it is inside the folder the harness keeps its records in.
fn confined(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let (Ok(root), Ok(found)) = (canonicalize(root), canonicalize(candidate)) else {
        return None;
    };
    (found.starts_with(&root) && found.is_file()).then_some(found)
}
