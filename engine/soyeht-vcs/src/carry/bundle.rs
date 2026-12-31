//! The bundle the target receives: its header read as text before git reads its objects, and the
//! rules for which references it may carry.

use super::{
    Error, Refusal, Result, Rules,
    git::{Git, is_object_id},
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

pub(super) struct Header {
    /// The commits the bundle builds on, which the repository must already have.
    pub(super) prerequisites: usize,
    /// The references it carries, as (object, name).
    pub(super) references: Vec<(String, String)>,
}

/// The bytes of the bundle at `path`, refused over what a move may carry.
pub(super) fn size(path: &Path, rules: &Rules) -> Result<u64> {
    let (bytes, limit) = (std::fs::metadata(path)?.len(), rules.limits.git_bytes);
    if bytes > limit {
        return Err(Refusal::TooLarge { bytes, limit }.into());
    }
    Ok(bytes)
}

/// Reads the lines of a bundle that come before its pack: the version line, the capabilities,
/// the prerequisites (`-<id> <comment>`) and the references (`<id> <name>`), up to the empty
/// line. A header over `max_bytes` is not a header.
pub(super) fn read_header(path: &Path, max_bytes: usize) -> Result<Header> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file.take(max_bytes as u64));
    let mut buf = Vec::new();
    let first = next_line(&mut reader, &mut buf)?.ok_or(Error::BundleInvalid)?;
    if first != b"# v2 git bundle" && first != b"# v3 git bundle" {
        return Err(Error::BundleInvalid);
    }
    let mut header = Header {
        prerequisites: 0,
        references: Vec::new(),
    };
    while let Some(line) = next_line(&mut reader, &mut buf)? {
        if line.is_empty() {
            return Ok(header);
        }
        read_line(line, &mut header)?;
    }
    // The pack never began: the header ran past the limit or the file ended.
    Err(Error::BundleInvalid)
}

fn next_line<'a>(
    reader: &mut impl BufRead,
    buf: &'a mut Vec<u8>,
) -> std::io::Result<Option<&'a [u8]>> {
    buf.clear();
    reader.read_until(b'\n', buf)?;
    // A line with no end is a header that was cut.
    Ok(buf
        .strip_suffix(b"\n")
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line)))
}

fn read_line(line: &[u8], header: &mut Header) -> Result<()> {
    if line.starts_with(b"@") {
        return Ok(());
    }
    if let Some(prerequisite) = line.strip_prefix(b"-") {
        let id = prerequisite
            .split(|byte| *byte == b' ')
            .next()
            .unwrap_or_default();
        let Ok(id) = std::str::from_utf8(id) else {
            return Err(Error::BundleInvalid);
        };
        if !is_object_id(id) {
            return Err(Error::BundleInvalid);
        }
        header.prerequisites += 1;
        return Ok(());
    }
    let line = std::str::from_utf8(line).map_err(|_| Error::BundleInvalid)?;
    let (id, name) = line.split_once(' ').ok_or(Error::BundleInvalid)?;
    if !is_object_id(id) {
        return Err(Error::BundleInvalid);
    }
    header.references.push((id.to_owned(), name.to_owned()));
    Ok(())
}

/// Whether the bundle's prerequisites are all in the repository, and its pack is whole.
pub(super) fn verifies(git: &Git, path: &Path) -> Result<bool> {
    let arguments = [
        OsStr::new("bundle"),
        OsStr::new("verify"),
        OsStr::new("--quiet"),
        path.as_os_str(),
    ];
    git.call(arguments).succeeds()
}
