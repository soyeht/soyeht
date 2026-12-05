//! `soyeht avatar build` and `soyeht avatar models` (ADR 0166, slice 9b): the frames an agent made
//! become the package the renderers draw. It works with no engine.
//!
//! - `models status` says whether the two face models are installed; `models install` downloads
//!   the ones that are not, from the model host, at the pinned commit, and keeps a file only if
//!   it is the pinned one. Nothing downloads by itself.
//! - `build --source PNG --frames DIR --out DIR [--progress true]` reads the source picture and
//!   the frames named for their ids in `DIR` (`soyeht avatar frames` lists them), finds the face,
//!   derives the places of this face, writes the package into the output folder and prints what it
//!   wrote. With `--progress true` each step is a JSON line on standard error.

use crate::args::{Flags, boolean, invalid};
use serde_json::{Value, json};
use soyeht_avatar_build::{
    Built, FaceModel, Inputs, ModelLandmarker, Progress, build, face_found, models,
};
use soyeht_cli::{Error, Result};
use soyeht_platform::fs::read_regular_under;
use soyeht_protocol::limits;
use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
};

/// The most a picture file may be: the avatar library's own limit for a source picture.
const PICTURE_BYTES: u64 = limits::AVATAR_PICTURE_BYTES as u64;

pub fn models_command(directory: &Path, rest: &[&str]) -> Result<Value> {
    match rest {
        ["status"] => Ok(status(directory)),
        ["install"] => {
            models::install(directory, |model| {
                // The person asked for the install: say what is being fetched.
                eprintln!("{}", json!({"installing": model.id, "bytes": model.bytes}));
            })?;
            Ok(status(directory))
        }
        _ => Err(invalid("avatar models status | avatar models install")),
    }
}

fn status(directory: &Path) -> Value {
    let listed: Vec<Value> = models::MODELS
        .iter()
        .map(|model| {
            json!({
                "id": model.id,
                "bytes": model.bytes,
                "sha256": model.sha256,
                "license": models::LICENSE,
                "installed": models::installed(directory, *model),
            })
        })
        .collect();
    json!({"models": listed})
}

pub fn build_command(directory: &Path, rest: &[&str]) -> Result<Value> {
    let flags = Flags::parse(rest, &["--source", "--frames", "--out", "--progress"])?;
    let source = PathBuf::from(flags.required("--source")?);
    let frames = PathBuf::from(flags.required("--frames")?);
    let out = PathBuf::from(flags.required("--out")?);
    let show = flags
        .get("--progress")
        .map(|value| boolean(value, "--progress"))
        .transpose()?
        .unwrap_or(false);
    let source_bytes = read_picture(&source)?;
    let mut frame = |id: &str| -> soyeht_avatar_build::Result<Vec<u8>> {
        read_regular_under(&frames, Path::new(&format!("{id}.png")), PICTURE_BYTES).map_err(
            |error| match error.kind() {
                io::ErrorKind::NotFound => soyeht_avatar_build::Error::MissingFrame(id.to_owned()),
                kind => soyeht_avatar_build::Error::Io(kind),
            },
        )
    };
    let mut landmarker = ModelLandmarker::new(FaceModel::open(directory)?);
    let built = build(
        &mut landmarker,
        Inputs {
            source: &source_bytes,
            frame: &mut frame,
        },
        |step| {
            if show {
                report(step);
            }
        },
    )?;
    built.write(&out)?;
    summary(&built, &out)
}

/// Whether the models see a face in the picture, for `check`: `checked` is false when they could
/// not look (not installed, or a picture they cannot read), and then `reason` says why.
pub fn face_of(directory: &Path, image: &Path) -> Value {
    let looked = read_picture(image).and_then(|bytes| Ok(face_found(directory, &bytes)?));
    match looked {
        Ok(found) => json!({"checked": true, "found": found}),
        Err(Error::AvatarBuild(error)) => json!({"checked": false, "reason": error.kind()}),
        Err(_) => json!({"checked": false, "reason": "io"}),
    }
}

fn read_picture(path: &Path) -> Result<Vec<u8>> {
    let name = path
        .file_name()
        .ok_or_else(|| invalid("--source names a file"))?;
    let root = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(read_regular_under(root, Path::new(name), PICTURE_BYTES)?)
}

fn report(step: Progress) {
    let line = json!({"stage": step.stage, "done": step.done, "total": step.total});
    // A progress line is best effort: a closed pipe does not stop the build.
    if writeln!(io::stderr(), "{line}").is_err() {
        // Nothing to do: the reader went away.
    }
}

fn summary(built: &Built, out: &Path) -> Result<Value> {
    let files: Vec<Value> = built
        .files
        .iter()
        .map(|(path, bytes)| json!({"path": path, "bytes": bytes.len()}))
        .collect();
    let package = &built.package;
    Ok(json!({
        "out": out.display().to_string(),
        "hash": built.hash().map_err(Error::from)?,
        "canvas": {"width": package.canvas.width, "height": package.canvas.height},
        "files": files,
        "frames": built.frames,
    }))
}
