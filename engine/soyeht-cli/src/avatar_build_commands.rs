//! `soyeht avatar build` and `soyeht avatar models` (ADR 0166, slice 9b): the frames an agent made
//! become the package the renderers draw. It works with no engine.
//!
//! - `models status` says whether the ONNX Runtime and the two face models are installed; `models
//!   install` downloads the ones that are not (the runtime from the Python Package Index, the
//!   models from the model host, at pinned addresses), and keeps a file only if it is the pinned
//!   one. Nothing downloads by itself, and nothing of the runtime is linked into this program.
//! - `build --source PNG --frames DIR --out DIR [--progress true]` reads the source picture and
//!   the frames named for their ids in `DIR` (`soyeht avatar frames` lists them), finds the face,
//!   derives the places of this face, writes the package into the output folder and prints what it
//!   wrote. With `--progress true` each step is a JSON line on standard error.

use crate::args::{Flags, boolean, invalid};
use serde_json::{Value, json};
use soyeht_avatar_build::{
    Built, FaceModel, Inputs, ModelLandmarker, Progress, build, face_found, models, runtime,
};
use soyeht_cli::{Error, Result};
use soyeht_platform::{
    fs::{WriteMode, read_regular_under, write_atomic},
    log,
};
use soyeht_protocol::limits;
use std::{
    io,
    path::{Path, PathBuf},
};

/// The most a picture file may be: the avatar library's own limit for a source picture.
const PICTURE_BYTES: u64 = limits::AVATAR_PICTURE_BYTES as u64;

pub fn models_command(directory: &Path, rest: &[&str]) -> Result<Value> {
    match rest {
        ["status"] => Ok(status(directory)),
        ["install"] => {
            models::install(directory, |id, bytes| {
                // The person asked for the install: say what is being fetched.
                log::event(
                    "avatar.model_install",
                    &[("model", id), ("bytes", &bytes.to_string())],
                );
            })?;
            Ok(status(directory))
        }
        _ => Err(invalid("avatar models status | avatar models install")),
    }
}

fn status(directory: &Path) -> Value {
    let mut listed: Vec<Value> = models::MODELS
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
    // The runtime the models run on: one download of the size of its wheel for this system.
    listed.insert(
        0,
        json!({
            "id": runtime::ID,
            "bytes": runtime::download_bytes().map_or(Value::Null, |bytes| json!(bytes)),
            "license": runtime::license().map_or(Value::Null, |license| json!(license)),
            "installed": runtime::installed(directory),
        }),
    );
    json!({"models": listed})
}

pub fn build_command(directory: &Path, rest: &[&str]) -> Result<Value> {
    let flags = Flags::parse(
        rest,
        &[
            "--source",
            "--frames",
            "--out",
            "--progress",
            "--progress-file",
        ],
    )?;
    let progress_file = flags.get("--progress-file").map(PathBuf::from);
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
                _ => soyeht_avatar_build::Error::FrameUnreadable(id.to_owned()),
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
            if let Some(file) = &progress_file {
                write_progress(file, step);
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
        Err(other) => {
            json!({"checked": false, "reason": other.io_kind().map_or("unreadable", |_| "io")})
        }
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

/// The last step of the build as a small JSON file, which the engine reads while the build runs
/// (`--progress-file`). A step that cannot be written is logged and the build goes on.
fn write_progress(file: &Path, step: Progress) {
    let text = json!({"stage": step.stage, "done": step.done, "total": step.total}).to_string();
    if let Err(error) = write_atomic(file, text.as_bytes(), WriteMode::OwnerOnly) {
        log::failure("avatar.progress_file_failed", &error);
    }
}

/// One step of the build, as a log line on standard error (`--progress true`).
fn report(step: Progress) {
    log::event(
        "avatar.build_step",
        &[
            ("stage", step.stage),
            ("done", &step.done.to_string()),
            ("total", &step.total.to_string()),
        ],
    );
}

fn summary(built: &Built, out: &Path) -> Result<Value> {
    let files: Vec<Value> = built
        .listing()?
        .iter()
        .map(|(path, bytes, sha256)| json!({"path": path, "bytes": bytes, "sha256": sha256}))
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
