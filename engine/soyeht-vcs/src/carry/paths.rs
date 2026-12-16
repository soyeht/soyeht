//! The names a tree holds, checked before anything is written: a path the person's machine
//! cannot hold safely refuses the whole move.

use super::{
    Error, Result,
    git::{Git, is_move_id, text_of},
    receive::Received,
    rules::{Rules, cut},
    source::git_path,
};
use std::{collections::HashMap, fs, path::Path};

/// Refuses the carried trees of a received move whose paths cannot exist safely here. It reads
/// the objects and writes nothing, so the caller may look before it makes a worktree.
pub fn check_paths(repository: &Path, rules: &Rules, received: &Received) -> Result<()> {
    let repository = soyeht_platform::fs::canonicalize(repository)?;
    let git = Git::open(&repository, rules.limits.command)?;
    check_trees(&git, rules, received)
}

pub(super) fn check_trees(git: &Git, rules: &Rules, received: &Received) -> Result<()> {
    if !is_move_id(&received.move_id) {
        return Err(Error::ManifestInvalid);
    }
    let fold = fold_case(git, rules)?;
    for commit in [&received.staged, &received.work].into_iter().flatten() {
        let listing = git
            .call(["ls-tree", "-r", "-z", "--full-tree", commit])
            .run()?;
        let listing = text_of(listing)?;
        let entries = entries_of(&listing);
        check_names(&entries, fold, rules)?;
        check_links(git, &entries, rules)?;
    }
    Ok(())
}

struct Entry<'a> {
    mode: &'a str,
    id: &'a str,
    path: &'a str,
}

fn entries_of(listing: &str) -> Vec<Entry<'_>> {
    listing
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut fields = meta.split(' ');
            let (mode, _kind, id) = (fields.next()?, fields.next()?, fields.next()?);
            Some(Entry { mode, id, path })
        })
        .collect()
}

fn check_names(entries: &[Entry<'_>], fold: bool, rules: &Rules) -> Result<()> {
    let mut spellings: HashMap<String, &str> = HashMap::new();
    for entry in entries {
        if bad_path(entry.path) {
            return Err(unsafe_path(entry.path, rules));
        }
        if fold {
            collide(entry.path, &mut spellings, rules)?;
        }
    }
    Ok(())
}

/// Two names that differ only by case are one name on a machine that folds case. Every folder on
/// the way counts, so a file `A` and a folder `a/` collide too.
fn collide<'a>(path: &'a str, seen: &mut HashMap<String, &'a str>, rules: &Rules) -> Result<()> {
    let mut end = 0;
    for component in path.split('/') {
        end += component.len();
        let prefix = &path[..end];
        end += 1;
        if let Some(spelling) = seen.insert(prefix.to_lowercase(), prefix)
            && spelling != prefix
        {
            return Err(unsafe_path(path, rules));
        }
    }
    Ok(())
}

fn unsafe_path(path: &str, rules: &Rules) -> Error {
    Error::UnsafePath(cut(path, rules.limits.listed_name_bytes))
}

fn bad_path(path: &str) -> bool {
    path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || has_drive(path)
        || path.split('/').any(bad_component)
}

/// A first component like `C:` names a drive on Windows.
fn has_drive(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or_default().as_bytes();
    first.len() >= 2 && first[0].is_ascii_alphabetic() && first[1] == b':'
}

/// A component that climbs, that is git's own folder in any case, that has a control character,
/// or that ends in a dot or a space (which a Windows file system drops).
fn bad_component(component: &str) -> bool {
    component.is_empty()
        || component.ends_with(['.', ' '])
        || component.chars().any(char::is_control)
        || component.eq_ignore_ascii_case(".git")
}

/// A link travels as a link and is never followed, but one that points out of the project would
/// be followed by every program that opens the file.
fn check_links(git: &Git, entries: &[Entry<'_>], rules: &Rules) -> Result<()> {
    let links: Vec<&Entry<'_>> = entries
        .iter()
        .filter(|entry| entry.mode == "120000")
        .collect();
    if links.is_empty() {
        return Ok(());
    }
    let ids: String = links.iter().map(|link| format!("{}\n", link.id)).collect();
    let batch = git
        .call(["cat-file", "--batch"])
        .input(ids.into_bytes())
        .run()?;
    let mut rest = batch.stdout.as_slice();
    for link in links {
        let Some((target, after)) = next_body(rest) else {
            return Err(Error::Command(crate::Error::CommandFailed));
        };
        rest = after;
        let target = std::str::from_utf8(target).map_err(|_| unsafe_path(link.path, rules))?;
        if escapes(link.path, target) {
            return Err(unsafe_path(link.path, rules));
        }
    }
    Ok(())
}

/// One answer of `cat-file --batch` (`<id> blob <size>`, the content, a newline) and what follows.
fn next_body(batch: &[u8]) -> Option<(&[u8], &[u8])> {
    let newline = batch.iter().position(|byte| *byte == b'\n')?;
    let size: usize = std::str::from_utf8(&batch[..newline])
        .ok()?
        .split(' ')
        .nth(2)?
        .parse()
        .ok()?;
    let body = batch.get(newline + 1..)?;
    Some((body.get(..size)?, body.get(size + 1..).unwrap_or_default()))
}

/// Whether a link at `path` with this target leaves the project, or reaches into git's folder.
fn escapes(path: &str, target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || has_drive(target) {
        return true;
    }
    // The folders between the project's root and the link are the room to climb.
    let mut depth = path.split('/').count().saturating_sub(1);
    for component in target.split('/') {
        match component {
            "" | "." => {}
            ".." if depth == 0 => return true,
            ".." => depth -= 1,
            _ if component.eq_ignore_ascii_case(".git") => return true,
            _ => depth += 1,
        }
    }
    false
}

/// Whether this machine holds two names that differ only by case as one, from the rules or by
/// asking the file system next to the repository's own files.
fn fold_case(git: &Git, rules: &Rules) -> Result<bool> {
    if let Some(fold) = rules.fold_case {
        return Ok(fold);
    }
    let probe = git_path(git, "soyeht-case-probe")?;
    fs::write(&probe, b"")?;
    let upper = probe.with_file_name("SOYEHT-CASE-PROBE");
    let folds = upper.exists();
    fs::remove_file(&probe)?;
    Ok(folds)
}
