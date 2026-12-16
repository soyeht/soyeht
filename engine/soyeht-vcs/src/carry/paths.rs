//! The names a tree holds, checked before anything is written: a path the person's machine
//! cannot hold safely refuses the whole move.

use super::{
    Error, Result,
    git::{Git, TreeEntry, is_move_id, text_of, tree_entries},
    receive::Received,
    rules::{Rules, cut},
};
use icu_normalizer::ComposingNormalizerBorrowed;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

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
    // The head too: when nothing is uncommitted it is the only tree, and it came from a stranger's
    // bundle like the rest.
    let mut commits = vec![&received.head];
    commits.extend([&received.staged, &received.work].into_iter().flatten());
    commits.dedup();
    for commit in commits {
        let listing = git
            .call(["ls-tree", "-r", "-z", "--full-tree", commit])
            .run()?;
        let listing = text_of(listing)?;
        let entries = tree_entries(&listing);
        check_names(&entries, fold, rules)?;
        check_links(git, &entries, fold, rules)?;
    }
    Ok(())
}

fn check_names(entries: &[TreeEntry<'_>], fold: bool, rules: &Rules) -> Result<()> {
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

/// Two names that differ only by case, or by how an accent is written (one character or a letter
/// and a mark), are one name on a machine that folds case. Every folder on the way counts, so a
/// file `A` and a folder `a/` collide too.
fn collide<'a>(path: &'a str, seen: &mut HashMap<String, &'a str>, rules: &Rules) -> Result<()> {
    let mut end = 0;
    for component in path.split('/') {
        end += component.len();
        let prefix = &path[..end];
        end += 1;
        if let Some(spelling) = seen.insert(fold_key(prefix), prefix)
            && spelling != prefix
        {
            return Err(unsafe_path(path, rules));
        }
    }
    Ok(())
}

/// The name as a machine that folds case and normalization holds it.
fn fold_key(name: &str) -> String {
    let nfc = ComposingNormalizerBorrowed::new_nfc();
    nfc.normalize(&nfc.normalize(name).to_lowercase())
        .into_owned()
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
/// or that ends in a dot or a space (which a Windows file system drops). The other names Windows
/// reserves (`CON`, `NUL`, the `~1` short names, alternate data streams) are left to Git for
/// Windows' `core.protectNTFS`, which `read-tree` applies when it writes.
fn bad_component(component: &str) -> bool {
    component.is_empty()
        || component.ends_with(['.', ' '])
        || component.chars().any(char::is_control)
        || component.eq_ignore_ascii_case(".git")
}

/// A link travels as a link and is never followed, but one that points out of the project would
/// be followed by every program that opens the file.
fn check_links(git: &Git, entries: &[TreeEntry<'_>], fold: bool, rules: &Rules) -> Result<()> {
    let links: Vec<&TreeEntry<'_>> = entries
        .iter()
        .filter(|entry| entry.mode == "120000")
        .collect();
    if links.is_empty() {
        return Ok(());
    }
    let paths: HashSet<String> = links.iter().map(|link| key_of(link.path, fold)).collect();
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
        if escapes(link.path, target, &paths, fold) {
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

/// How a link's path is looked up: always as one normalization (a case-sensitive file system
/// still treats a letter with a mark written as one character or as two as one name), and with
/// case folded where the machine folds case.
fn key_of(path: &str, fold: bool) -> String {
    if fold {
        fold_key(path)
    } else {
        ComposingNormalizerBorrowed::new_nfc()
            .normalize(path)
            .into_owned()
    }
}

/// Whether a link at `path` with this target leaves the project, reaches into git's folder, or
/// goes through another link of the tree on the way. A folder that is a link can lead anywhere
/// (`r -> .` and then `r/r/../../..` climbs out), so the target is read as written and any link
/// before its last component refuses it. The last component may be a link: that link is checked
/// as an entry of its own.
fn escapes(path: &str, target: &str, links: &HashSet<String>, fold: bool) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || has_drive(target) {
        return true;
    }
    // The folders between the project's root and the link are the room to climb.
    let mut stack: Vec<&str> = path.split('/').collect();
    stack.pop();
    let components: Vec<&str> = target
        .split('/')
        .filter(|component| !matches!(*component, "" | "."))
        .collect();
    for (at, component) in components.iter().enumerate() {
        if *component == ".." {
            if stack.pop().is_none() {
                return true;
            }
        } else if component.eq_ignore_ascii_case(".git")
            || component.ends_with(['.', ' '])
            || has_short_name_mark(component)
        {
            // A name that ends in a dot or a space is the name without it on Windows, and a
            // `~` and a digit is the form of an 8.3 short name (`LONGLI~1`): either could stand
            // for a link (`r./r./..`) that this lookup does not see.
            return true;
        } else {
            stack.push(component);
            let last = at + 1 == components.len();
            if !last && links.contains(&key_of(&stack.join("/"), fold)) {
                return true;
            }
        }
    }
    false
}

/// A `~` followed by a digit, as in the short name Windows gives a long one.
fn has_short_name_mark(component: &str) -> bool {
    component
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

static PROBES: AtomicU64 = AtomicU64::new(0);

/// Whether this machine holds two names that differ only by case as one, from the rules or by
/// asking the file system the worktree will be on. The answer belongs to the caller, which knows
/// where the worktree is made; the probe is only the fallback when it gives none, and it writes
/// (and removes) a hidden file in the folder above the repository. A folder that cannot be
/// written to is taken as folding.
fn fold_case(git: &Git, rules: &Rules) -> Result<bool> {
    if let Some(fold) = rules.fold_case {
        return Ok(fold);
    }
    let folder = git.root().parent().unwrap_or(git.root());
    let name = format!(
        ".soyeht-case-probe-{}-{}",
        std::process::id(),
        PROBES.fetch_add(1, Ordering::Relaxed)
    );
    let probe = folder.join(&name);
    let Ok(()) = fs::write(&probe, b"") else {
        return Ok(true);
    };
    let folds = folder.join(name.to_uppercase()).exists();
    fs::remove_file(&probe)?;
    Ok(folds)
}
