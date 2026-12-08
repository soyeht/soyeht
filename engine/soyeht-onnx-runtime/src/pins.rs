//! What is pinned: the runtime of each system, and the check of an installed library against it.

use crate::{install::InstallError, load::LoadError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use soyeht_platform::fs::read_regular_under;
use std::{
    collections::BTreeMap,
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

/// The path of the library after it was read whole and found to be the pinned file. A file that is
/// longer than the pin is not read whole.
pub fn verified_library(models: &Path) -> Result<PathBuf, LoadError> {
    let library = &pinned().map_err(|_| LoadError::Unsupported)?.library;
    let folder = folder(models);
    let bytes =
        read_regular_under(&folder, Path::new(&library.name), library.size).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => LoadError::Missing,
                _ => LoadError::Changed,
            }
        })?;
    if is_pinned(&bytes, library.size, &library.sha256) {
        Ok(folder.join(&library.name))
    } else {
        Err(LoadError::Changed)
    }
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
