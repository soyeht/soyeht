//! The native artifact: the files of one session of a harness in one file (contract 26,
//! sections 6.2 and 9.2).
//!
//! It is the line `SOYEHT-NATIVE 1`, a line of JSON that names the adapter, the session and each
//! file with its size, and then the bytes of the files, one after the other. The source packs
//! what its adapter's declaration lists. The target does not believe the artifact: it reads the
//! header against its own copy of the declaration, and a name, a count or a size that is not the
//! declaration's refuses the whole artifact, which turns the move into `package`.

use super::layout::{Layout, is_session_id};
use serde::{Deserialize, Serialize};
use soyeht_platform::fs::{
    WriteMode, create_private_dir, has_other_links, publish_new, read_regular_held_under,
    rename_no_replace, write_atomic,
};
use soyeht_protocol::limits;
use std::{io, path::Path};

const MAGIC: &str = "SOYEHT-NATIVE 1";
/// The longest header line: a name, a size and a few separators for each of the files.
const HEADER_BYTES: usize = 2048;
/// Names the move that placed a session folder, so only that move may take it again on retry.
const MARKER: &str = ".soyeht-move";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    adapter: String,
    session: String,
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    bytes: u64,
}

/// Why the source leaves the native artifact out. None of them refuses the move.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Left {
    /// The adapter cannot carry a session it cannot resume without a file that holds grants.
    Grants,
    /// The session has no folder here, or its id is not one a folder can be named by.
    NoSession,
    /// A file the session cannot be resumed without is not there.
    Missing,
    /// A file is a link, has another hard link, or is opened by a name that is not the
    /// declaration's.
    Unsafe,
    /// A file is not a regular file, or the files together are over `moveNativeBytes`.
    Unfit,
    /// A file could not be read.
    Unreadable,
}

impl Left {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Grants => "grants",
            Self::NoSession => "no_session",
            Self::Missing => "missing",
            Self::Unsafe => "unsafe",
            Self::Unfit => "unfit",
            Self::Unreadable => "unreadable",
        }
    }
}

/// Why the target does not place the artifact. The move continues from the package.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The artifact is not what this adapter's declaration describes.
    Malformed,
    /// A file that can hold permission grants, which this machine decides for itself.
    Grants,
    /// The harness has no folder of sessions here.
    NoFolder,
    /// The harness already has a session of that id here: nothing is replaced.
    Exists,
    /// The adapter could not fix what depends on the folder.
    Rewrite,
    /// A file or a folder could not be written.
    Unwritable,
}

impl Refused {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Grants => "grants",
            Self::NoFolder => "no_folder",
            Self::Exists => "exists",
            Self::Rewrite => "rewrite",
            Self::Unwritable => "unwritable",
        }
    }
}

fn left_of(error: &io::Error) -> Left {
    match error.kind() {
        io::ErrorKind::NotFound => Left::Missing,
        io::ErrorKind::InvalidInput => Left::Unsafe,
        // A file that is not a regular file, or one larger than what is left of the limit.
        io::ErrorKind::InvalidData => Left::Unfit,
        _ => Left::Unreadable,
    }
}

/// Writes the artifact of `session` to `into`, off the Core lock. Everything it reads lies in the
/// session's own folder, by the names the declaration lists, and is opened without following a link.
pub(crate) fn pack(layout: &Layout, session: &str, into: &Path) -> Result<(), Left> {
    if !layout.can_carry() {
        return Err(Left::Grants);
    }
    if !is_session_id(session) {
        return Err(Left::NoSession);
    }
    let folder = layout.folder_of(session);
    if !std::fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir()) {
        return Err(Left::NoSession);
    }
    let mut room = limits::MOVE_NATIVE_BYTES as u64;
    let mut entries = Vec::new();
    let mut body = Vec::new();
    for file in layout.files.iter().filter(|file| !file.grants) {
        let read = read_regular_held_under(&folder, Path::new(file.name), room);
        let (open, bytes) = match read {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !file.required => continue,
            Err(error) => return Err(left_of(&error)),
        };
        if has_other_links(&open).map_err(|error| left_of(&error))? {
            return Err(Left::Unsafe);
        }
        room = room.saturating_sub(bytes.len() as u64);
        entries.push(Entry {
            name: file.name.to_owned(),
            bytes: bytes.len() as u64,
        });
        body.extend_from_slice(&bytes);
    }
    let header = Header {
        adapter: layout.name.to_owned(),
        session: session.to_owned(),
        files: entries,
    };
    let line = serde_json::to_vec(&header).map_err(|_| Left::Unreadable)?;
    let mut whole = format!("{MAGIC}\n").into_bytes();
    whole.extend_from_slice(&line);
    whole.push(b'\n');
    whole.extend_from_slice(&body);
    if whole.len() > limits::MOVE_NATIVE_BYTES {
        return Err(Left::Unfit);
    }
    write_atomic(into, &whole, WriteMode::OwnerOnly).map_err(|_| Left::Unreadable)
}

/// Whether `pack` would find a session to carry, by what the folder holds and without reading it:
/// what the sheet says ("a native move is likely") before anything is fenced.
pub(crate) fn likely(layout: &Layout, session: &str) -> bool {
    if !layout.can_carry() || !is_session_id(session) {
        return false;
    }
    let folder = layout.folder_of(session);
    let mut room = limits::MOVE_NATIVE_BYTES as u64;
    for file in layout.files.iter().filter(|file| !file.grants) {
        match std::fs::symlink_metadata(folder.join(file.name)) {
            Ok(found) if found.is_file() && found.len() <= room => room -= found.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound && !file.required => {}
            _ => return false,
        }
    }
    true
}

/// What the artifact says, read against the target's declaration.
struct Parsed<'a> {
    session: String,
    files: Vec<(String, &'a [u8])>,
}

fn line<'a>(whole: &mut &'a [u8], limit: usize) -> Option<&'a [u8]> {
    let end = whole
        .iter()
        .take(limit + 1)
        .position(|byte| *byte == b'\n')?;
    let (found, rest) = whole.split_at(end);
    *whole = &rest[1..];
    Some(found)
}

fn parse<'a>(layout: &Layout, whole: &'a [u8]) -> Result<Parsed<'a>, Refused> {
    let mut rest = whole;
    if line(&mut rest, MAGIC.len()) != Some(MAGIC.as_bytes()) {
        return Err(Refused::Malformed);
    }
    let header: Header = line(&mut rest, HEADER_BYTES)
        .and_then(|text| serde_json::from_slice(text).ok())
        .ok_or(Refused::Malformed)?;
    if header.adapter != layout.name || !is_session_id(&header.session) {
        return Err(Refused::Malformed);
    }
    let mut files = Vec::new();
    for entry in &header.files {
        let name = layout.files.iter().find(|file| file.name == entry.name);
        match name {
            Some(file) if file.grants => return Err(Refused::Grants),
            None => return Err(Refused::Malformed),
            Some(_) => {}
        }
        if files
            .iter()
            .any(|(held, _): &(String, &[u8])| *held == entry.name)
        {
            return Err(Refused::Malformed);
        }
        let size = usize::try_from(entry.bytes).map_err(|_| Refused::Malformed)?;
        if size > rest.len() {
            return Err(Refused::Malformed);
        }
        let (bytes, after) = rest.split_at(size);
        rest = after;
        files.push((entry.name.clone(), bytes));
    }
    let lacks = layout
        .files
        .iter()
        .any(|file| file.required && !files.iter().any(|(held, _)| held == file.name));
    if !rest.is_empty() || lacks {
        return Err(Refused::Malformed);
    }
    Ok(Parsed {
        session: header.session,
        files,
    })
}

/// Places the session of `whole` in the harness's own folder as the session `whole` names, for a
/// harness that will run in `cwd`, and gives the session's id. The files are written in a folder
/// of the move's own beside the place, and the folder is renamed into it as the last step, so a
/// session is there whole or not at all, and one that is there already is never replaced.
pub(crate) fn place(
    layout: &Layout,
    move_id: &str,
    whole: &[u8],
    cwd: &str,
) -> Result<String, Refused> {
    let parsed = parse(layout, whole)?;
    if !super::layout::exists(&layout.sessions) {
        return Err(Refused::NoFolder);
    }
    let target = layout.folder_of(&parsed.session);
    if let Ok(found) = std::fs::symlink_metadata(&target) {
        return if found.is_dir() && placed_by(&target, move_id) {
            Ok(parsed.session)
        } else {
            Err(Refused::Exists)
        };
    }
    let staging = layout.staging_of(move_id);
    remove(&staging);
    create_private_dir(&staging).map_err(|_| Refused::Unwritable)?;
    let written = write_files(layout, &parsed, &staging, cwd)
        .and_then(|()| {
            publish_new(
                &staging.join(MARKER),
                move_id.as_bytes(),
                WriteMode::OwnerOnly,
            )
            .map_err(|_| Refused::Unwritable)
        })
        .and_then(|()| {
            rename_no_replace(&staging, &target).map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    Refused::Exists
                } else {
                    Refused::Unwritable
                }
            })
        });
    match written {
        Ok(()) => Ok(parsed.session),
        Err(refused) => {
            remove(&staging);
            Err(refused)
        }
    }
}

fn placed_by(folder: &Path, move_id: &str) -> bool {
    let Ok((open, bytes)) =
        read_regular_held_under(folder, Path::new(MARKER), move_id.len() as u64)
    else {
        // ignored: no valid marker means this move did not place the folder
        return false;
    };
    has_other_links(&open).is_ok_and(|other| !other) && bytes == move_id.as_bytes()
}

fn write_files(
    layout: &Layout,
    parsed: &Parsed<'_>,
    staging: &Path,
    cwd: &str,
) -> Result<(), Refused> {
    for (name, bytes) in &parsed.files {
        let fixed = match layout.rewrite {
            Some(rewrite) => rewrite(name.as_str(), bytes, cwd).ok_or(Refused::Rewrite)?,
            None => bytes.to_vec(),
        };
        publish_new(&staging.join(name), &fixed, WriteMode::OwnerOnly)
            .map_err(|_| Refused::Unwritable)?;
    }
    Ok(())
}

/// Takes a folder this module made away. One that is not there is what was asked for.
pub(crate) fn remove(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => soyeht_platform::log::failure(
            "engine.move_native_remove_failed",
            &crate::errors::io(error),
        ),
    }
}
