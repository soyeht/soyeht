//! Git LFS keeps a large file's content on a server and a small pointer in the repository. A
//! pointer that only this machine has points at content only this machine can give, so the move
//! refuses it. Nothing here starts `git lfs`: the pointers are read as text.

use super::{Refusal, Result, source::Source};
use std::fs;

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
    let printed = source
        .git
        .call(["check-attr", "-z", "--stdin", "filter"])
        .input(input)
        .run()?;
    let fields: Vec<&[u8]> = printed.stdout.split(|byte| *byte == 0).collect();
    Ok(fields
        .chunks(3)
        .any(|entry| entry.get(2) == Some(&&b"lfs"[..])))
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
