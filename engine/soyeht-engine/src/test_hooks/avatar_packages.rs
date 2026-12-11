//! The program that builds an avatar's package, as the end-to-end suite has it (ADR 0166, slice
//! 12, ADR 0091): it makes a package of three files in the folder the engine names, with no models
//! and no network, so a client can fetch a package the engine really built, checked and published.
//! The picture is larger than a range of the wire, so a fetch takes more than one request for it.

use crate::{
    avatar_builder::{
        AvatarBuilder, BuildJob, BuildReport, Built, Framed, FramesJob, Installed, ModelState,
        ModelsRead, Step,
    },
    immutable_file::hex_digest,
};
use soyeht_protocol::AvatarPackageFile;
use std::{fs, path::Path};

/// The bytes of a picture of a package: the same for every build, and not worth compressing.
const PICTURE_BYTES: usize = 600_000;
const STEPS: u32 = 3;
/// What this stand-in says to what it does not do: it builds the package from the folder the engine
/// names, and makes no pictures.
const NOT_HERE: &str = "unsupported";
/// What a build needs, as `soyeht avatar models status` names it.
const MODEL_IDS: [&str; 3] = ["onnxruntime", "face-detector", "face-landmarker"];

pub struct StandInBuilder;

fn picture() -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    (0..PICTURE_BYTES)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_be_bytes()[0]
        })
        .collect()
}

fn write(out: &Path, path: &str, bytes: &[u8]) -> Result<AvatarPackageFile, &'static str> {
    let target = out.join(path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|_| "io")?;
    }
    fs::write(target, bytes).map_err(|_| "io")?;
    Ok(AvatarPackageFile {
        path: path.to_owned(),
        bytes: bytes.len().to_string(),
        sha256: hex_digest(bytes),
    })
}

impl AvatarBuilder for StandInBuilder {
    fn build(&self, job: &BuildJob, step: &(dyn Fn(Step) + Sync)) -> Built {
        let reported = |done| Step {
            stage: "frame".into(),
            done,
            total: STEPS,
        };
        step(reported(1));
        let document = br#"{"format":"soyeht-avatar","stand":"in"}"#;
        let files = vec![
            write(&job.out, soyeht_avatar::DOCUMENT, document)?,
            write(&job.out, "base.png", &picture())?,
            write(&job.out, "eyes/blink.png", &[7; 300])?,
        ];
        step(reported(STEPS));
        let hash = soyeht_avatar::package_hash(
            files
                .iter()
                .map(|file| (file.path.as_str(), file.sha256.as_str())),
        );
        Ok(BuildReport { hash, files })
    }

    fn make_frames(&self, _job: &FramesJob, _step: &(dyn Fn(Step) + Sync)) -> Framed {
        Err(NOT_HERE)
    }

    fn remake_frame(&self, _job: &FramesJob, _frame: &str, _attempt: u32) -> Installed {
        Err(NOT_HERE)
    }

    /// The models are there: a build of this stand-in needs none, and a client that asks what is
    /// installed (or asks to install it) must not be told it cannot be answered.
    fn models(&self, _data: &Path) -> ModelsRead {
        Ok(MODEL_IDS
            .iter()
            .map(|id| ModelState {
                id: (*id).to_owned(),
                bytes: None,
                installed: true,
                reason: None,
            })
            .collect())
    }

    /// Nothing is fetched, so no step is told: what is installed is as it was.
    fn install_models(
        &self,
        data: &Path,
        _progress_file: &Path,
        _step: &(dyn Fn(Step) + Sync),
    ) -> ModelsRead {
        self.models(data)
    }
}
