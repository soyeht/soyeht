//! The ONNX Runtime, as the person's own file (ADR 0166 section 8). Nothing of it is linked into the
//! `soyeht` program or fetched by itself: `soyeht avatar models install` downloads the runtime's
//! wheel from the Python Package Index (Microsoft's own `onnxruntime` package, MIT), checks the
//! wheel against its pinned size and SHA-256, takes out of it the library, its license and its
//! third-party notices, and checks each of those too. The library is checked again before it is
//! loaded, by its full path (`ort`'s `load-dynamic`), so a file somebody changed is never loaded.
//!
//! The pins are data, `scripts/third_party/onnxruntime.json`, which the voice models of the
//! Windows and Linux app read as well: one source for the runtime.

use crate::error::{Error, Result};
use crate::models::{download, hex_digest, make_folders};
use ort::environment::Environment;
use serde::Deserialize;
use soyeht_platform::{
    fs::{WriteMode, read_regular_under, write_atomic},
    library::{self, LibraryError},
};
use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

/// What `models status` calls it.
pub const ID: &str = "onnxruntime";
const PINS: &str = include_str!("../../../scripts/third_party/onnxruntime.json");
/// What a download may hold beyond its pinned size.
const SLACK: usize = 1024;

#[derive(Deserialize)]
struct Pins {
    version: String,
    license: String,
    platforms: BTreeMap<String, Platform>,
}

/// The runtime of one system: the wheel, and the three files taken out of it.
#[derive(Deserialize)]
pub struct Platform {
    wheel: Pinned,
    library: Entry,
    notices: Vec<Entry>,
}

#[derive(Deserialize)]
struct Pinned {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    name: String,
    size: u64,
    sha256: String,
}

fn pins() -> Result<&'static Pins> {
    static PARSED: OnceLock<Option<Pins>> = OnceLock::new();
    PARSED
        .get_or_init(|| serde_json::from_str(PINS).ok())
        .as_ref()
        .ok_or(Error::Runtime("the pinned runtime list does not read"))
}

fn platform() -> Result<&'static Platform> {
    let key = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    pins()?
        .platforms
        .get(&key)
        .ok_or(Error::Runtime("no runtime is pinned for this system"))
}

/// The license of the runtime, for `models status`.
pub fn license() -> Result<&'static str> {
    Ok(&pins()?.license)
}

/// The size of the runtime's wheel, which is what an install fetches.
pub fn download_bytes() -> Result<u64> {
    Ok(platform()?.wheel.size)
}

fn directory(data: &Path) -> Result<PathBuf> {
    Ok(crate::models::folder(data).join(format!("onnxruntime-{}", pins()?.version)))
}

fn read_entry(data: &Path, entry: &Entry) -> Result<Vec<u8>> {
    let directory = directory(data)?;
    let bytes =
        read_regular_under(&directory, Path::new(&entry.name), entry.size).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => Error::ModelMissing(ID),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput => {
                    Error::ModelChecksum(ID)
                }
                kind => Error::Io(kind),
            }
        })?;
    if bytes.len() as u64 != entry.size || hex_digest(&bytes) != entry.sha256 {
        return Err(Error::ModelChecksum(ID));
    }
    Ok(bytes)
}

/// Whether the library is installed and is the pinned file.
pub fn installed(data: &Path) -> bool {
    platform().is_ok_and(|platform| read_entry(data, &platform.library).is_ok())
}

/// The path of the library, after checking it is the pinned file.
fn verified_library(data: &Path) -> Result<PathBuf> {
    let platform = platform()?;
    read_entry(data, &platform.library)?;
    Ok(directory(data)?.join(&platform.library.name))
}

/// The one entry `path` of the wheel, at most `size` bytes of it.
fn entry_of(wheel: &[u8], entry: &Entry) -> Result<Vec<u8>> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(wheel)).map_err(|_| Error::ModelChecksum(ID))?;
    let file = archive
        .by_name(&entry.path)
        .map_err(|_| Error::ModelChecksum(ID))?;
    let mut bytes = Vec::new();
    // One byte more than pinned: a longer entry is caught by its size and is not read whole.
    file.take(entry.size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::ModelChecksum(ID))?;
    Ok(bytes)
}

/// Fetches the runtime if the library is not installed, and keeps only what is pinned.
pub(crate) fn install(data: &Path, step: &mut impl FnMut(&str, u64)) -> Result<()> {
    if installed(data) {
        return Ok(());
    }
    let platform = platform()?;
    make_folders(data)?;
    soyeht_platform::fs::ensure_private_dir(&directory(data)?)
        .map_err(|_| Error::Io(std::io::ErrorKind::PermissionDenied))?;
    step(ID, platform.wheel.size);
    let wheel = download(&platform.wheel.url, platform.wheel.size as usize + SLACK)?;
    if wheel.len() as u64 != platform.wheel.size || hex_digest(&wheel) != platform.wheel.sha256 {
        return Err(Error::ModelChecksum(ID));
    }
    // The notices first and the library last: the library is what says it is installed.
    for entry in platform
        .notices
        .iter()
        .chain(std::iter::once(&platform.library))
    {
        let bytes = entry_of(&wheel, entry)?;
        if bytes.len() as u64 != entry.size || hex_digest(&bytes) != entry.sha256 {
            return Err(Error::ModelChecksum(ID));
        }
        write_atomic(
            &directory(data)?.join(&entry.name),
            &bytes,
            WriteMode::OwnerOnly,
        )?;
    }
    Ok(())
}

/// The runtime loaded into this process: `ort` loads a library once, whatever path is asked for
/// after.
static LOADED: Mutex<Option<Arc<Environment>>> = Mutex::new(None);

/// Loads the installed runtime once for the process: the library is checked, opened by its full path
/// and handed to `ort`, and its environment is kept. A runtime that is not installed, is not the
/// pinned file or will not load is an error with a kind, and is tried again at the next call.
pub(crate) fn load(data: &Path) -> Result<Arc<Environment>> {
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(environment) = loaded.as_ref() {
        return Ok(Arc::clone(environment));
    }
    let path = verified_library(data)?;
    library::preload(&path).map_err(|error| {
        Error::Runtime(match error {
            LibraryError::Missing | LibraryError::Relative => "the runtime library is not there",
            LibraryError::MissingDependency => {
                "the runtime needs the Microsoft Visual C++ runtime, which is not installed: install the Visual C++ Redistributable"
            }
            LibraryError::Load => "the system would not load the runtime library",
        })
    })?;
    let builder = ort::init_from(&path)
        .map_err(|_| Error::Runtime("the runtime library is not one ort can use"))?;
    let environment = Arc::new(
        builder
            .build()
            .map_err(|_| Error::Runtime("the runtime did not start"))?,
    );
    *loaded = Some(Arc::clone(&environment));
    Ok(environment)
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
        let data = soyeht_platform::testing::scratch_dir("avatar-runtime");
        assert!(!installed(&data));
        assert!(matches!(load(&data), Err(Error::ModelMissing(ID))));
        let platform = platform().unwrap();
        let folder = directory(&data).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join(&platform.library.name),
            b"a library somebody changed",
        )
        .unwrap();
        assert!(matches!(load(&data), Err(Error::ModelChecksum(ID))));
        assert!(!installed(&data));
    }
}
