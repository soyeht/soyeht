//! The ONNX Runtime of the build (ADR 0166 section 8): `soyeht-onnx-runtime`'s, which pins, installs
//! and loads it for every program of ours that needs it, kept under the models folder of the data
//! directory. Nothing of it is linked or fetched by itself: `soyeht avatar models install` downloads
//! it on request, and a load checks the library against its pin again just before.

use crate::error::{Error, Result};
use soyeht_onnx_runtime::ort::environment::Environment;
use soyeht_onnx_runtime::{InstallError, LoadError};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What `models status` calls it.
pub const ID: &str = soyeht_onnx_runtime::ID;

/// The models folder of the data directory, which holds the runtime and the face models' folder.
fn root(data: &Path) -> PathBuf {
    data.join("models")
}

/// The license of the runtime, for `models status`.
pub fn license() -> &'static str {
    soyeht_onnx_runtime::license()
}

/// The size of the runtime's wheel, which is what an install fetches; `unsupported` when no runtime
/// is pinned for this system.
pub fn download_bytes() -> Result<u64> {
    Ok(soyeht_onnx_runtime::pinned()
        .map_err(install_error)?
        .download_bytes())
}

/// Whether the library is installed and is the pinned file.
pub fn installed(data: &Path) -> bool {
    soyeht_onnx_runtime::verified_library(&root(data)).is_ok()
}

fn install_error(error: InstallError) -> Error {
    match error {
        InstallError::Unsupported => {
            Error::Unsupported("no ONNX Runtime is pinned for this system")
        }
        InstallError::Fetch => Error::ModelDownload("the runtime could not be fetched"),
        InstallError::Status(_) => Error::ModelDownload("the host did not give the runtime"),
        InstallError::Mismatch => Error::ModelChecksum(ID),
        InstallError::Write => Error::Io(std::io::ErrorKind::PermissionDenied),
    }
}

fn load_error(error: LoadError) -> Error {
    match error {
        LoadError::Unsupported => Error::Unsupported(error.sentence()),
        LoadError::Missing => Error::ModelMissing(ID),
        LoadError::Changed => Error::ModelChecksum(ID),
        // A stray file is not a wrong runtime: the sentence says what to do.
        _ => Error::Runtime(error.sentence()),
    }
}

/// Fetches the runtime if it is not installed; `step` is told, with its size, before the fetch.
pub(crate) fn install(data: &Path, step: &mut impl FnMut(&str, u64)) -> Result<()> {
    fetch_unless(installed(data), || {
        let wheel = download_bytes()?;
        soyeht_onnx_runtime::install(&root(data), &mut |share| {
            if share == 0.0 {
                step(ID, wheel);
            }
        })
        .map_err(install_error)
    })
}

/// What is installed is not fetched, so there is no step to tell: a screen counting the runtime as
/// the first of three would show a download that does not happen.
fn fetch_unless(installed: bool, fetch: impl FnOnce() -> Result<()>) -> Result<()> {
    if installed { Ok(()) } else { fetch() }
}

/// The runtime loaded into this process: the library is checked against its pin, opened by its full
/// path and handed to `ort`. A runtime that is not installed, is not the pinned file or will not
/// load is an error with a kind, and is tried again at the next call.
pub(crate) fn load(data: &Path) -> Result<Arc<Environment>> {
    soyeht_onnx_runtime::environment(&root(data)).map_err(load_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_runtime_is_not_fetched_and_a_missing_one_is() {
        let mut fetched = 0;
        fetch_unless(true, || {
            fetched += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            fetched, 0,
            "nothing is fetched or announced for what is installed"
        );
        fetch_unless(false, || {
            fetched += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(fetched, 1);
    }
}
