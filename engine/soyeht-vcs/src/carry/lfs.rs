//! Git LFS keeps a large file's content on a server and a small pointer in the repository. A
//! pointer that only this machine has points at content only this machine can give, so the move
//! refuses it; a pointer the arrival holds is the person's to fetch, and they are told. Nothing
//! here starts `git lfs`: the pointers are read as text.

use super::{Refusal, Result, git::Git, git::names_of, rules::Rules, source::Source};
use std::{fs, path::Path};

const POINTER_START: &[u8] = b"version https://git-lfs.github.com/spec/v1";
/// A pointer is a few lines; a blob larger than this is not one.
const POINTER_BYTES: u64 = 1024;

/// Refuses a move that would carry LFS content the remote does not have: a changed file that an
/// attribute hands to LFS (its clean filter is off, so the pointer would never be made), or a
/// pointer in a commit the remote lacks.
pub(super) fn check(source: &Source, changed: &[String]) -> Result<()> {
    if uses_lfs(source, changed)? || unpushed_pointer(source)? {
        return Err(Refusal::LfsUnpushed.into());
    }
    Ok(())
}

fn uses_lfs(source: &Source, changed: &[String]) -> Result<bool> {
    let present: Vec<&String> = changed
        .iter()
        .filter(|path| fs::symlink_metadata(source.git.root().join(path)).is_ok())
        .collect();
    if present.is_empty() {
        return Ok(false);
    }
    let mut input = Vec::new();
    for path in present {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    Ok(!handed_to_lfs(&source.git, input)?.is_empty())
}

/// Of the NUL-terminated `paths`, those an attribute hands to Git LFS.
fn handed_to_lfs(git: &Git, paths: Vec<u8>) -> Result<Vec<String>> {
    let printed = git
        .call(["check-attr", "-z", "--stdin", "filter"])
        .input(paths)
        .run()?;
    let fields: Vec<&[u8]> = printed.stdout.split(|byte| *byte == 0).collect();
    let mut found = Vec::new();
    for entry in fields.chunks(3) {
        if entry.get(2) == Some(&&b"lfs"[..]) {
            found.extend(names_of(entry[0])?);
        }
    }
    Ok(found)
}

/// What a checkout that downloads nothing left for the person to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsLeft {
    /// The host the worktree's `.lfsconfig` names for `git lfs pull`, when it names one.
    pub server: Option<String>,
}

/// Whether `worktree` holds Git LFS pointers where its files should be, as an arrival's does.
pub fn pointers_left(worktree: &Path, rules: &Rules) -> Result<Option<LfsLeft>> {
    let worktree = soyeht_platform::fs::canonicalize(worktree)?;
    let git = Git::open_arrival(&worktree, rules.limits.command)?;
    // Untracked files too: what was new on the source arrives untracked.
    let present = git
        .call([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .run()?;
    if present.stdout.is_empty() {
        return Ok(None);
    }
    let held = handed_to_lfs(&git, present.stdout)?
        .iter()
        .any(|path| is_pointer(&worktree.join(path)));
    if !held {
        return Ok(None);
    }
    Ok(Some(LfsLeft {
        server: server_of(&git)?,
    }))
}

/// A file that cannot be read, or is not a file, is not a pointer.
fn is_pointer(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= POINTER_BYTES)
        && fs::read(path).is_ok_and(|content| content.starts_with(POINTER_START))
}

/// The host of the address the worktree's `.lfsconfig` gives `git lfs pull`.
fn server_of(git: &Git) -> Result<Option<String>> {
    let file = git.root().join(".lfsconfig");
    if !fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file()) {
        return Ok(None);
    }
    // The keys in the order `git-lfs` takes them.
    for key in ["lfs.url", "remote.origin.lfsurl"] {
        let found = git
            .call(["config", "--file", ".lfsconfig", "--get", key])
            .run_any()?;
        if found.status.success() {
            return Ok(host_of(String::from_utf8_lossy(&found.stdout).trim()));
        }
    }
    Ok(None)
}

/// The longest name a host can have.
const HOST_CHARACTERS: usize = 253;

/// The host (and port) of a Git LFS address, as the person reads where a request goes: a URL, or
/// the `user@host:path` form of ssh. Only what a host is written with is shown and anything else
/// is `?`, so an address cannot pass for another. `None` for an address that names no host.
fn host_of(address: &str) -> Option<String> {
    let authority = match address.split_once("://") {
        Some((_, rest)) => rest.split(['/', '?', '#']).next().unwrap_or_default(),
        None => {
            let (before, _) = address.split_once(':')?;
            Some(before).filter(|before| !before.contains('/'))?
        }
    };
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let shown: String = host
        .chars()
        .take(HOST_CHARACTERS)
        .map(|character| match character {
            '.' | '-' | '_' | ':' | '[' | ']' => character,
            _ if character.is_ascii_alphanumeric() => character,
            _ => '?',
        })
        .collect();
    (!shown.is_empty()).then_some(shown)
}

fn unpushed_pointer(source: &Source) -> Result<bool> {
    let listed = source
        .git
        .call([
            "rev-list",
            "--objects",
            &source.head,
            "--not",
            "--remotes=origin",
        ])
        .run()?;
    let mut names = Vec::new();
    for line in listed.stdout.split(|byte| *byte == b'\n') {
        let id = line.split(|byte| *byte == b' ').next().unwrap_or_default();
        names.extend_from_slice(id);
        names.push(b'\n');
    }
    let sizes = source
        .git
        .call([
            "cat-file",
            "--batch-check=%(objecttype) %(objectsize) %(objectname)",
        ])
        .input(names)
        .run()?;
    let mut small = Vec::new();
    for line in String::from_utf8_lossy(&sizes.stdout).lines() {
        let mut fields = line.split(' ');
        let (Some("blob"), Some(size), Some(id)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if size.parse::<u64>().is_ok_and(|size| size <= POINTER_BYTES) {
            small.extend_from_slice(id.as_bytes());
            small.push(b'\n');
        }
    }
    if small.is_empty() {
        return Ok(false);
    }
    let bodies = source
        .git
        .call(["cat-file", "--batch"])
        .input(small)
        .run()?;
    Ok(any_pointer(&bodies.stdout))
}

/// Whether one body of `cat-file --batch` output (`<id> blob <size>`, the content, a newline)
/// starts a pointer.
fn any_pointer(mut rest: &[u8]) -> bool {
    while let Some(newline) = rest.iter().position(|byte| *byte == b'\n') {
        let size = String::from_utf8_lossy(&rest[..newline])
            .split(' ')
            .nth(2)
            .and_then(|size| size.parse::<usize>().ok());
        let (Some(size), Some(body)) = (size, rest.get(newline + 1..)) else {
            return false;
        };
        let Some(content) = body.get(..size) else {
            return false;
        };
        if content.starts_with(POINTER_START) {
            return true;
        }
        rest = body.get(size + 1..).unwrap_or_default();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn the_host_of_an_address_is_what_a_request_would_reach() {
        for (address, host) in [
            (
                "https://token@files.example.invalid:8443/repo?x=1",
                Some("files.example.invalid:8443"),
            ),
            ("ssh://git@host.example/org/repo", Some("host.example")),
            ("git@host.example:org/repo", Some("host.example")),
            ("http://good.example@evil.example/", Some("evil.example")),
            ("https://\u{e9}vil.example/", Some("?vil.example")),
            ("https://a b.example/", Some("a?b.example")),
            ("file:///var/store", None),
            ("../store", None),
            ("./a:b", None),
        ] {
            assert_eq!(host_of(address).as_deref(), host, "{address}");
        }
    }
}
