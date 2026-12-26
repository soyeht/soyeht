//! The manifest (`package.json`) of an npm package that is installed on this machine: the one
//! place the engine asks a harness's package for its version (contract 05, "The version"; ADR 0194).
//! Reading it runs nothing.

use crate::streak::{Streak, first_failure, recovered};
use serde::Deserialize;
use soyeht_platform::{
    fs,
    log::{self, Failure as _},
};
use std::{io, path::Path, sync::Mutex};

const FILE: &str = "package.json";
/// The largest manifest that is read.
const LARGEST: u64 = 64 * 1024;

/// The two entries of a manifest that say what is installed. The rest of the file is passed over.
#[derive(Deserialize)]
pub(crate) struct Manifest {
    pub(crate) name: Option<String>,
    pub(crate) version: Option<String>,
}

/// The manifest in `folder`. It is a plain file of at most [`LARGEST`] bytes: a link is not
/// followed, and a pipe is refused without waiting for who writes to it. A larger file, and one
/// that is no JSON of a manifest, is [`io::ErrorKind::InvalidData`].
pub(crate) fn read(folder: &Path) -> io::Result<Manifest> {
    let bytes = fs::read_regular_under(folder, Path::new(FILE), LARGEST)?;
    serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// The manifests that could not be read: logged at the first, at each change of kind, and at the
/// first after any manifest was read.
static UNREAD: Mutex<Streak> = Mutex::new(Streak::once());

/// Logs that a manifest could not be read, with the kind of the failure and never its path or text.
pub(crate) fn unread(error: &io::Error) {
    if first_failure(&UNREAD, &error.failure_kind()) {
        log::failure("engine.harness_manifest_unread", error);
    }
}

/// A manifest was read: the next failure is logged again.
pub(crate) fn was_read() {
    recovered(&UNREAD);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_of(written: &[u8]) -> io::Result<Manifest> {
        let folder = crate::test_paths::scratch_folder("manifest");
        std::fs::write(folder.join(FILE), written)?;
        read(&folder)
    }

    #[test]
    fn the_name_and_the_version_are_taken_and_the_rest_is_passed_over() {
        let manifest =
            read_of(br#"{"version":"1.2.3","bin":{"x":"y"},"name":"@a/b","files":[1]}"#).unwrap();
        assert_eq!(manifest.name.as_deref(), Some("@a/b"));
        assert_eq!(manifest.version.as_deref(), Some("1.2.3"));
        let bare = read_of(br#"{"type":"module"}"#).unwrap();
        assert!(bare.name.is_none() && bare.version.is_none());
    }

    #[test]
    fn a_manifest_that_is_missing_too_large_or_no_json_is_a_failure_with_a_kind() {
        let folder = crate::test_paths::scratch_folder("manifest");
        let kind = |read: io::Result<Manifest>| read.err().map(|error| error.kind());
        assert_eq!(kind(read(&folder)), Some(io::ErrorKind::NotFound));
        for written in [&b"not json"[..], br#"{"version":7}"#, br#"{"version":"1.2"#] {
            assert_eq!(kind(read_of(written)), Some(io::ErrorKind::InvalidData));
        }
        // Valid JSON of the largest size is read, and one byte more is not.
        let sized = |size: usize| {
            let text = r#"{"version":"1.2.3"}"#;
            format!("{text}{}", " ".repeat(size - text.len())).into_bytes()
        };
        let largest = usize::try_from(LARGEST).unwrap();
        assert!(read_of(&sized(largest)).is_ok());
        let above = read_of(&sized(largest + 1));
        assert_eq!(kind(above), Some(io::ErrorKind::InvalidData));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_or_a_link_in_place_of_the_manifest_is_refused_and_never_waited_for() {
        let folder = crate::test_paths::scratch_folder("manifest");
        let made = std::process::Command::new("mkfifo")
            .arg(folder.join(FILE))
            .status()
            .unwrap();
        assert!(made.success());
        assert!(read(&folder).is_err());
        let linked = crate::test_paths::scratch_folder("manifest");
        std::fs::write(linked.join("other.json"), r#"{"version":"1.2.3"}"#).unwrap();
        fs::symlink("other.json", linked.join(FILE)).unwrap();
        assert!(read(&linked).is_err());
    }
}
