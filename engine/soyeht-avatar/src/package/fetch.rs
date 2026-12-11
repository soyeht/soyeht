//! What a client checks before it keeps a package it fetched (contract 19 section 8): the listing
//! the engine gave (`Avatar.build.files` and `packageHash`) and each file it read. The engine
//! checks the same before it publishes a package; a client does not trust the engine for it,
//! because the package is kept on a disk and drawn from there. The Swift clients pass the same
//! cases (`contracts/vectors/avatar-package-fetch.json`).

use super::{
    hash::{package_hash, sha256_hex},
    limits::{MAX_DOCUMENT_BYTES, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES},
    validate::plain_png_path,
};
use std::collections::HashSet;

/// The path of the document, the one file of a package that is not a picture.
pub const DOCUMENT: &str = "avatar.json";

/// Why a listing or a file was not taken. The kinds are the names the vector file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// More files than the format allows (its pictures and the document).
    TooManyFiles,
    /// An entry that is not well formed: a hash or a size that is not what the wire writes, an
    /// empty file, a path no package has, or a path that is already listed (a name that differs
    /// only in case is the same file on some systems).
    BadEntry,
    /// The listing has no `avatar.json`.
    NoDocument,
    /// A file larger than the format allows.
    FileOverLimit,
    /// The pictures together are larger than the format allows.
    PackageTooLarge,
    /// The listing is not the package named by `packageHash`.
    HashMismatch,
    /// A file that was read is not the size or the hash its entry says.
    FileMismatch,
}

impl FetchError {
    /// The stable name of the kind.
    pub fn kind(self) -> &'static str {
        match self {
            Self::TooManyFiles => "too_many_files",
            Self::BadEntry => "bad_entry",
            Self::NoDocument => "no_document",
            Self::FileOverLimit => "file_over_limit",
            Self::PackageTooLarge => "package_too_large",
            Self::HashMismatch => "hash_mismatch",
            Self::FileMismatch => "file_mismatch",
        }
    }
}

/// One file of a listing, as `AvatarPackageFile` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

impl Entry {
    /// An entry from the wire's strings: `bytes` is a decimal with no sign and no leading zero.
    pub fn from_wire(path: &str, bytes: &str, sha256: &str) -> Result<Entry, FetchError> {
        let canonical = !bytes.is_empty()
            && bytes.bytes().all(|b| b.is_ascii_digit())
            && (bytes == "0" || !bytes.starts_with('0'));
        let bytes = bytes
            .parse::<u64>()
            .ok()
            .filter(|_| canonical)
            .ok_or(FetchError::BadEntry)?;
        Ok(Entry {
            path: path.to_owned(),
            bytes,
            sha256: sha256.to_owned(),
        })
    }
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `files` list the package `package_hash` names, within the format's limits. The checks
/// run in this order and the first that fails is the answer: the number of files, then each entry
/// in turn (its hash, its size, its path, a path listed before, its size against the limit of its
/// kind), then the document, then the pictures' total, then the hash of the whole.
pub fn check_listing(package_hash_wanted: &str, files: &[Entry]) -> Result<(), FetchError> {
    if files.len() > MAX_FILES + 1 {
        return Err(FetchError::TooManyFiles);
    }
    let mut seen = HashSet::new();
    let mut pictures = 0u64;
    for file in files {
        let document = file.path == DOCUMENT;
        if !is_sha256(&file.sha256)
            || file.bytes == 0
            || !(document || plain_png_path(&file.path))
            || !seen.insert(file.path.to_ascii_lowercase())
        {
            return Err(FetchError::BadEntry);
        }
        let limit = if document {
            MAX_DOCUMENT_BYTES as u64
        } else {
            MAX_FILE_BYTES
        };
        if file.bytes > limit {
            return Err(FetchError::FileOverLimit);
        }
        if !document {
            pictures += file.bytes;
        }
    }
    // A name is a file or a folder: `a.png` and `a.png/b.png` cannot both be on a disk.
    let folder_is_a_file = seen.iter().any(|path| {
        path.match_indices('/')
            .any(|(at, _)| seen.contains(&path[..at]))
    });
    if folder_is_a_file {
        return Err(FetchError::BadEntry);
    }
    if !files.iter().any(|file| file.path == DOCUMENT) {
        return Err(FetchError::NoDocument);
    }
    if pictures > MAX_TOTAL_BYTES {
        return Err(FetchError::PackageTooLarge);
    }
    let listed = package_hash(
        files
            .iter()
            .map(|file| (file.path.as_str(), file.sha256.as_str())),
    );
    if listed != package_hash_wanted {
        return Err(FetchError::HashMismatch);
    }
    Ok(())
}

/// Whether `data` is the file `entry` lists: its size and its SHA-256.
pub fn check_file(entry: &Entry, data: &[u8]) -> Result<(), FetchError> {
    if u64::try_from(data.len()).ok() == Some(entry.bytes) && sha256_hex(data) == entry.sha256 {
        Ok(())
    } else {
        Err(FetchError::FileMismatch)
    }
}
