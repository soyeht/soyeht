//! The two face models, pinned, and their install (ADR 0166 section 8): nothing is bundled and
//! nothing is fetched by itself. `soyeht avatar models install` downloads each file from the
//! model host at a pinned commit and keeps it only if its SHA-256 is the pinned one; a model that
//! is not the pinned file is never given to the runtime.
//!
//! The files are the three networks of Google's MediaPipe Face Landmarker bundle
//! (`face_landmarker.task`, float16, Apache-2.0) converted to ONNX by a third party; the third,
//! the blendshapes, is not used. The same networks are what the lab's first avatar was built
//! with, through the original runtime, so a face built here lands where the lab's did (`docs/
//! avatar-build.md`).

use crate::error::{Error, Result};
use soyeht_onnx_runtime::{Curl, InstallError, download};
use soyeht_platform::fs::{
    PrivateDirError, WriteMode, ensure_private_dir, read_regular_under, write_atomic,
};
use std::path::{Path, PathBuf};

/// The SHA-256 of `bytes` as lowercase hexadecimal: the one helper (`soyeht-onnx-runtime`'s).
pub(crate) use soyeht_onnx_runtime::sha256_hex as hex_digest;

/// The repository of the converted models, at the commit the checksums below were taken from.
const HOST: &str = "https://huggingface.co/t9749/mediapipe-face-landmarker-onnx/resolve/5c3cc92b90fee044d05504404ed52983b3fd8eab";
/// The license of the face models, as the model card of the repository says it.
pub const LICENSE: &str = "Apache-2.0";

/// One model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub file: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// The face detector (BlazeFace, short range) and the landmark model (478 points).
pub const DETECTOR: Model = Model {
    id: "face-detector",
    file: "face_detector.onnx",
    sha256: "c0a93c2f5bbe0fafeb24c0ae3443f9f941f0e3e9019e0ac69453a2e638cb3242",
    bytes: 418_475,
};
pub const LANDMARKER: Model = Model {
    id: "face-landmarker",
    file: "face_landmarks_detector.onnx",
    sha256: "3cdfb2d9d9b3cfea1420e399e4a580b020083f91440ca68d3682bd0f2626a2e3",
    bytes: 4_921_016,
};
pub const MODELS: [Model; 2] = [DETECTOR, LANDMARKER];

/// The folder of the models inside the data folder.
pub fn folder(data: &Path) -> PathBuf {
    data.join("models").join("avatar")
}

/// The bytes of an installed model, checked against the pinned size and checksum.
pub(crate) fn read(data: &Path, model: Model) -> Result<Vec<u8>> {
    let bytes =
        read_regular_under(&folder(data), Path::new(model.file), model.bytes).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => Error::ModelMissing(model.id),
                // A file that is not regular, or is longer than the pin, is not the pinned file.
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::InvalidInput => {
                    Error::ModelChecksum(model.id)
                }
                kind => Error::Io(kind),
            }
        })?;
    if bytes.len() as u64 != model.bytes || hex_digest(&bytes) != model.sha256 {
        return Err(Error::ModelChecksum(model.id));
    }
    Ok(bytes)
}

/// Whether a model is installed and is the pinned file.
pub fn installed(data: &Path, model: Model) -> bool {
    read(data, model).is_ok()
}

/// Makes the folders of the models, owner-only.
pub(crate) fn make_folders(data: &Path) -> Result<()> {
    for parent in [data.join("models"), folder(data)] {
        ensure_private_dir(&parent).map_err(|error| match error {
            PrivateDirError::Io(error) => Error::Io(error.kind()),
            _ => Error::Io(std::io::ErrorKind::PermissionDenied),
        })?;
    }
    Ok(())
}

/// Installs the ONNX Runtime and then every model that is not installed. `step` is called with the
/// id of what is about to be fetched, so a screen can show what it is doing.
pub fn install(data: &Path, mut step: impl FnMut(&str, u64)) -> Result<()> {
    make_folders(data)?;
    crate::runtime::install(data, &mut step)?;
    for model in MODELS {
        if installed(data, model) {
            continue;
        }
        step(model.id, model.bytes);
        let url = format!("{HOST}/{}", model.file);
        let body =
            download(&Curl, &url, model.bytes, model.sha256).map_err(|error| match error {
                InstallError::Mismatch => Error::ModelChecksum(model.id),
                InstallError::Status(_) => {
                    Error::ModelDownload("the model host did not give the file")
                }
                _ => Error::ModelDownload("the model host could not be reached"),
            })?;
        write_atomic(&folder(data).join(model.file), &body, WriteMode::OwnerOnly)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_model_that_is_not_installed_is_reported_by_id_and_one_that_is_not_the_pinned_file_is_refused()
     {
        let data = soyeht_platform::testing::scratch_dir("avatar-models");
        assert!(matches!(
            read(&data, DETECTOR),
            Err(Error::ModelMissing("face-detector"))
        ));
        let directory = folder(&data);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(DETECTOR.file), b"not the model").unwrap();
        assert!(matches!(
            read(&data, DETECTOR),
            Err(Error::ModelChecksum("face-detector"))
        ));
        // A file longer than the pin is refused without being read whole.
        fs::write(
            directory.join(DETECTOR.file),
            vec![0u8; DETECTOR.bytes as usize + 10],
        )
        .unwrap();
        assert!(matches!(
            read(&data, DETECTOR),
            Err(Error::ModelChecksum("face-detector"))
        ));
        assert!(!installed(&data, DETECTOR));
    }
}
