//! The program that builds an avatar's package, as the end-to-end suite has it (ADR 0166, slice
//! 12, ADR 0091): it makes a package of three files in the folder the engine names, with no models
//! and no network, so a client can fetch a package the engine really built, checked and published.
//! The picture is larger than a range of the wire, so a fetch takes more than one request for it.
//!
//! A test steers what a screen of the face section sees with files in the data directory, as the
//! other hooks do: `test-avatar-models` holding `missing` makes the face models not installed (an
//! install writes `installed` into it); `test-avatar-hold` makes the install and the making of the
//! pictures wait at their step while it exists; `test-avatar-face-fail` makes the making of the
//! pictures fail with the kind it holds.

use crate::{
    avatar_builder::{
        AvatarBuilder, BuildJob, BuildReport, Built, Framed, FramesJob, Installed, ModelState,
        ModelsRead, Step,
    },
    immutable_file::hex_digest,
};
use soyeht_protocol::AvatarPackageFile;
use std::{fs, path::Path};

/// What this stand-in says to what it does not do: it builds the package and keeps the models in
/// a file.
const NOT_HERE: &str = "unsupported";
const MODELS_MARKER: &str = "test-avatar-models";
const HOLD_MARKER: &str = "test-avatar-hold";
const FAIL_MARKER: &str = "test-avatar-face-fail";
/// How long a held step waits for the marker to go: a test that forgot it is not held for ever.
const HOLD_LIMIT: u32 = 1_200;
/// The pictures the stand-in says it makes, and the step it holds at.
const PICTURES: u32 = 16;
const HELD_PICTURE: u32 = 3;
/// What the three models of the build weigh, as the real ones do.
const MODEL_SIZES: [(&str, u64); 3] = [
    ("onnxruntime", 16_755_432),
    ("face-detector", 418_475),
    ("face-landmarker", 4_921_016),
];

/// Waits while the hold marker is in the data directory.
fn held(data: &Path) {
    for _ in 0..HOLD_LIMIT {
        if !data.join(HOLD_MARKER).is_file() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn models_missing(data: &Path) -> bool {
    fs::read_to_string(data.join(MODELS_MARKER)).is_ok_and(|text| text.trim() == "missing")
}

/// The bytes of a picture of a package: the same for every build, and not worth compressing.
const PICTURE_BYTES: usize = 600_000;
const STEPS: u32 = 3;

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

    fn make_frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Framed {
        for done in 1..=PICTURES {
            step(Step {
                stage: "generate".into(),
                done,
                total: PICTURES,
            });
            if done == HELD_PICTURE {
                held(&job.data);
            }
        }
        match fs::read_to_string(job.data.join(FAIL_MARKER)) {
            Ok(kind) => Err(crate::avatars::build::kind_named(kind.trim())),
            Err(_) => Ok(vec!["A".to_owned(), "blink".to_owned()]),
        }
    }

    fn remake_frame(&self, _job: &FramesJob, _frame: &str, _attempt: u32) -> Installed {
        Err(NOT_HERE)
    }

    fn models(&self, data: &Path) -> ModelsRead {
        let missing = models_missing(data);
        Ok(MODEL_SIZES
            .iter()
            .map(|(id, bytes)| ModelState {
                id: (*id).to_owned(),
                bytes: Some(*bytes),
                installed: !missing,
                reason: None,
            })
            .collect())
    }

    fn install_models(
        &self,
        data: &Path,
        _progress_file: &Path,
        step: &(dyn Fn(Step) + Sync),
    ) -> ModelsRead {
        step(Step {
            stage: MODEL_SIZES[1].0.into(),
            done: 1,
            total: 3,
        });
        held(data);
        fs::write(data.join(MODELS_MARKER), b"installed").map_err(|_| "io")?;
        self.models(data)
    }
}
