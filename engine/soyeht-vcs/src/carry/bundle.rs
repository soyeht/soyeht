//! The bundle the target receives: its header read as text before git reads its objects, and the
//! rules for which references it may carry.

use super::{
    Error, Result,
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

/// Reads the lines of a bundle that come before its pack: the version line, the capabilities,
/// the prerequisites (`-<id> <comment>`) and the references (`<id> <name>`), up to the empty
/// line. A header over `max_bytes` is not a header.
pub(super) fn read_header(path: &Path, max_bytes: usize) -> Result<Header> {
    let file = File::open(path)?;
    let mut lines = BufReader::new(file.take(max_bytes as u64)).lines();
    let first = lines.next().ok_or(Error::BundleInvalid)??;
    if first != "# v2 git bundle" && first != "# v3 git bundle" {
        return Err(Error::BundleInvalid);
    }
    let mut header = Header {
        prerequisites: 0,
        references: Vec::new(),
    };
    for line in lines {
        let line = line?;
        if line.is_empty() {
            return Ok(header);
        }
        read_line(&line, &mut header)?;
    }
    // The pack never began: the header ran past the limit or the file ended.
    Err(Error::BundleInvalid)
}

fn read_line(line: &str, header: &mut Header) -> Result<()> {
    if line.starts_with('@') {
        return Ok(());
    }
    if let Some(prerequisite) = line.strip_prefix('-') {
        let id = prerequisite.split(' ').next().unwrap_or_default();
        if !is_object_id(id) {
            return Err(Error::BundleInvalid);
        }
        header.prerequisites += 1;
        return Ok(());
    }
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
