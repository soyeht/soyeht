//! What is pinned: the runtime of each system, and the check of an installed library against it.

use crate::{install::InstallError, load::LoadError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use soyeht_platform::fs::read_regular_held_under;
use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// What a screen or `models status` calls it.
pub const ID: &str = "onnxruntime";
const PINS: &str = include_str!("../../../scripts/third_party/onnxruntime.json");

#[derive(Deserialize)]
struct Pins {
    version: String,
    license: String,
    platforms: BTreeMap<String, Pinned>,
}

/// The runtime of one system: the wheel, and the three files taken out of it.
#[derive(Deserialize)]
pub struct Pinned {
    pub(crate) wheel: Pin,
    pub(crate) library: Entry,
    pub(crate) notices: Vec<Entry>,
}

impl Pinned {
    /// The size of the wheel, which is what an install fetches.
    pub fn download_bytes(&self) -> u64 {
        self.wheel.size
    }

    /// The host the wheel is fetched from (`files.pythonhosted.org`), for the line that says where an
    /// install goes before the person agrees.
    pub fn download_host(&self) -> &str {
        let rest = self
            .wheel
            .url
            .split_once("://")
            .map_or(self.wheel.url.as_str(), |(_, rest)| rest);
        rest.split(['/', '?', '#']).next().unwrap_or(rest)
    }
}

#[derive(Deserialize)]
pub(crate) struct Pin {
    pub(crate) url: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

/// One file of the wheel, and what it must be once taken out.
#[derive(Deserialize)]
pub(crate) struct Entry {
    /// Its path inside the wheel.
    pub(crate) path: String,
    /// What it is called where it is kept.
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

fn pins() -> Option<&'static Pins> {
    static PARSED: OnceLock<Option<Pins>> = OnceLock::new();
    PARSED
        .get_or_init(|| serde_json::from_str(PINS).ok())
        .as_ref()
}

/// The runtime pinned for this system, or `Unsupported` when there is none.
pub fn pinned() -> Result<&'static Pinned, InstallError> {
    let key = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    pins()
        .and_then(|pins| pins.platforms.get(&key))
        .ok_or(InstallError::Unsupported)
}

/// The license of the runtime, for a screen that lists the licenses.
pub fn license() -> &'static str {
    pins().map_or("MIT", |pins| pins.license.as_str())
}

/// The folder of the runtime under `models`, the models folder of a data directory; it names the
/// version.
pub fn folder(models: &Path) -> PathBuf {
    let version = pins().map_or("unpinned", |pins| pins.version.as_str());
    models.join(format!("onnxruntime-{version}"))
}

/// The SHA-256 of `bytes` as lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn is_pinned(bytes: &[u8], size: u64, sha256: &str) -> bool {
    u64::try_from(bytes.len()).is_ok_and(|length| length == size) && sha256_hex(bytes) == sha256
}

/// The library, when it is installed with its pinned size: a light check, fit for asking often (the
/// SHA-256 is checked by `verified_library`, which a load does).
pub fn installed_library(models: &Path) -> Option<PathBuf> {
    // A system with no pinned runtime has no library installed.
    let Ok(pinned) = pinned() else {
        return None;
    };
    let library = &pinned.library;
    let path = folder(models).join(&library.name);
    std::fs::metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == library.size)
        .then_some(path)
}

/// The installed runtime, checked against its pin and held: the library's handle (open since the
/// bytes were read, and on Windows denying every other writer and deleter), and the path to load.
pub(crate) struct Held {
    /// Keeps the checked file open until the library is loaded.
    pub(crate) file: File,
    /// The library's path.
    pub(crate) path: PathBuf,
}

/// The runtime in `models` checked against `runtime`'s pin: the folder holds only the pinned
/// names, each a regular file that is no link, and the library is the pinned bytes.
pub(crate) fn held_with(models: &Path, runtime: &Pinned) -> Result<Held, LoadError> {
    let folder = folder(models);
    only_the_pinned_files(&folder, runtime)?;
    let library = &runtime.library;
    let (file, bytes) = read_regular_held_under(&folder, Path::new(&library.name), library.size)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => LoadError::Missing,
            _ => LoadError::Changed,
        })?;
    if is_pinned(&bytes, library.size, &library.sha256) {
        Ok(Held {
            file,
            path: folder.join(&library.name),
        })
    } else {
        Err(LoadError::Changed)
    }
}

/// The runtime's folder holds nothing but the pinned names: a library loads the libraries it needs
/// from beside itself before looking elsewhere on some systems, so a planted file next to it would
/// run in the process even when the library itself is the pinned file. A name that is not pinned is
/// `Stray` (a `.DS_Store` is one: the install removes it and downloads nothing); a pinned name that
/// is not a regular file is `Changed`.
fn only_the_pinned_files(folder: &Path, runtime: &Pinned) -> Result<(), LoadError> {
    let pinned: Vec<&str> = std::iter::once(&runtime.library)
        .chain(&runtime.notices)
        .map(|entry| entry.name.as_str())
        .collect();
    let entries = std::fs::read_dir(folder).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => LoadError::Missing,
        _ => LoadError::Changed,
    })?;
    let mut stray = false;
    for entry in entries {
        let entry = entry.map_err(|_| LoadError::Changed)?;
        let name = entry.file_name();
        if !pinned.contains(&name.to_string_lossy().as_ref()) {
            stray = true;
            continue;
        }
        let regular = std::fs::symlink_metadata(entry.path())
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink());
        if !regular {
            return Err(LoadError::Changed);
        }
    }
    if stray { Err(LoadError::Stray) } else { Ok(()) }
}

/// Removes what the runtime's folder holds that is not a pinned name (a link is removed, not
/// followed).
pub(crate) fn remove_strays(models: &Path, runtime: &Pinned) -> std::io::Result<()> {
    let folder = folder(models);
    let pinned: Vec<&str> = std::iter::once(&runtime.library)
        .chain(&runtime.notices)
        .map(|entry| entry.name.as_str())
        .collect();
    for entry in std::fs::read_dir(&folder)? {
        let entry = entry?;
        if pinned.contains(&entry.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// The runtime of this system, checked and held.
pub(crate) fn held(models: &Path) -> Result<Held, LoadError> {
    held_with(models, pinned().map_err(|_| LoadError::Unsupported)?)
}

/// The path of the library after it was read whole and found to be the pinned file, in a folder
/// that holds nothing else. A file that is longer than the pin is not read whole.
pub fn verified_library(models: &Path) -> Result<PathBuf, LoadError> {
    held(models).map(|held| held.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_the_app_runs_on_has_a_pinned_runtime_with_notices_and_hashes() {
        let pins = pins().unwrap();
        assert_eq!(pins.platforms.len(), 5);
        for (system, platform) in &pins.platforms {
            for hash in std::iter::once(&platform.wheel.sha256)
                .chain(std::iter::once(&platform.library.sha256))
                .chain(platform.notices.iter().map(|n| &n.sha256))
            {
                assert!(
                    hash.len() == 64
                        && hash
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                    "{system}"
                );
            }
            assert!(
                platform
                    .wheel
                    .url
                    .starts_with("https://files.pythonhosted.org/")
            );
            assert_eq!(platform.notices.len(), 2, "{system}");
            // The files are named for what is kept, never a path.
            assert!(!platform.library.name.contains('/'), "{system}");
        }
    }

    fn runtime_in(folder: &Path) -> Pinned {
        // A runtime whose library and notices are small files: what a test checks is the folder.
        let entry = |name: &str, content: &[u8]| Entry {
            path: name.into(),
            name: name.into(),
            size: content.len() as u64,
            sha256: sha256_hex(content),
        };
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("lib"), b"library").unwrap();
        std::fs::write(folder.join("LICENSE"), b"license").unwrap();
        Pinned {
            wheel: Pin {
                url: String::new(),
                size: 0,
                sha256: String::new(),
            },
            library: entry("lib", b"library"),
            notices: vec![entry("LICENSE", b"license")],
        }
    }

    #[test]
    fn a_folder_that_holds_anything_but_the_pinned_files_is_not_the_runtime() {
        let models = soyeht_platform::testing::scratch_dir("onnx-runtime-folder");
        let folder = folder(&models);
        let runtime = runtime_in(&folder);
        assert!(held_with(&models, &runtime).is_ok());
        // A file beside the library, which the library's own loader would take before the system's.
        std::fs::write(folder.join("libstdc++.so.6"), b"planted").unwrap();
        assert_eq!(held_with(&models, &runtime).err(), Some(LoadError::Stray));
        remove_strays(&models, &runtime).unwrap();
        assert!(held_with(&models, &runtime).is_ok());
        // A folder where a pinned file belongs, and a link.
        std::fs::remove_file(folder.join("LICENSE")).unwrap();
        std::fs::create_dir(folder.join("LICENSE")).unwrap();
        assert_eq!(held_with(&models, &runtime).err(), Some(LoadError::Changed));
        std::fs::remove_dir(folder.join("LICENSE")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("lib", folder.join("LICENSE")).unwrap();
            assert_eq!(held_with(&models, &runtime).err(), Some(LoadError::Changed));
        }
    }

    #[test]
    fn a_runtime_that_is_not_installed_or_is_not_the_pinned_file_is_not_loaded() {
        let models = soyeht_platform::testing::scratch_dir("onnx-runtime-pins");
        assert_eq!(installed_library(&models), None);
        assert_eq!(verified_library(&models), Err(LoadError::Missing));
        let pinned = pinned().unwrap();
        let folder = folder(&models);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(&pinned.library.name),
            b"a library somebody changed",
        )
        .unwrap();
        assert_eq!(verified_library(&models), Err(LoadError::Changed));
        assert_eq!(installed_library(&models), None);
        // The pinned size with other bytes passes the light check and not the load's.
        std::fs::write(
            folder.join(&pinned.library.name),
            vec![0u8; pinned.library.size as usize],
        )
        .unwrap();
        assert!(installed_library(&models).is_some());
        assert_eq!(verified_library(&models), Err(LoadError::Changed));
    }
}
