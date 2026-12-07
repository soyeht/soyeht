//! Building an avatar's package, and reading it back (ADR 0166 slice 9b, contract 19 section 7).
//!
//! `avatar.build` takes a folder of frames on the engine's computer and starts the build as a
//! background job of its own: the program is the `soyeht` command line the engine ships next to
//! itself (`soyeht avatar build`), run by the bounded runner with a deadline, so the ONNX runtime
//! never loads into the engine and a crash of it cannot take the engine down. The Core lock is held
//! for the two changes of state only (to `building`, then to `ready` or `failed`), never while the
//! build runs. The build writes its package into `<avatar>/package.building` and the finished
//! package replaces `<avatar>/package` only after every file was read back and checked against the
//! hash and the SHA-256 the program reported, so the package a client reads is whole or is not there.
//!
//! - **State**: `Avatar.build` (`none`, `building`, `ready`, `failed`); a failure is a stable kind
//!   and never a message. An engine that stops while a build runs fails it with the kind
//!   `interrupted` when it starts again, so `building` is only ever a build that is running. The
//!   build belongs to the avatar: one at a time, and an avatar that is being built is not deleted.
//! - **Progress**: `avatar.build.progress`, not durable, one event for each step the program
//!   reports in its progress file, which a thread of the job reads while the program runs.
//! - **Reading**: `avatar.package.read` answers a range of one file of a ready package as an
//!   attachment, under the hash the caller read, so a phone that fetches the package never mixes
//!   two builds.

use super::{avatar_directory, changed, engine_change, stored_avatar};
use crate::{
    avatar_builder::{AvatarBuilder, BuildJob, BuildReport, Step},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    immutable_file::hex_digest,
    model,
};
use serde_json::{Value, json};
use soyeht_platform::fs::read_regular_under;
use soyeht_protocol::{
    AttachmentRef, AvatarBuild, AvatarBuildParams, AvatarBuildResult, AvatarPackageReadParams,
    AvatarPackageReadResult, event, limits, method,
};
use soyeht_store::avatars as library;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};
use uuid::Uuid;

const PACKAGE: &str = "package";
const BUILDING: &str = "package.building";
const PROGRESS_FILE: &str = "build-progress.json";
/// The most a file of a package may be: the loader's own limit.
const MAX_FILE_BYTES: u64 = soyeht_avatar::MAX_FILE_BYTES;

/// The states of a build.
const NONE: &str = "none";
const BUILDING_STATE: &str = "building";
const READY: &str = "ready";
const FAILED: &str = "failed";

/// The kinds a failure may have, which the contract lists. The program reports the first twelve;
/// the engine itself finds the rest.
const FAILURE_KINDS: [&str; 17] = [
    "missing_frame",
    "frame_size",
    "no_face",
    "face_too_small",
    "face_near_edge",
    "model_missing",
    "model_checksum",
    "model_download",
    "package",
    "picture",
    "runtime",
    "io",
    "unreadable_frames",
    "build_program_missing",
    "build_failed",
    "timed_out",
    "interrupted",
];

/// The kind of the list that a program's word names, or `build_failed` for any other.
pub(crate) fn kind_named(word: &str) -> &'static str {
    FAILURE_KINDS
        .iter()
        .find(|kind| **kind == word)
        .copied()
        .unwrap_or("build_failed")
}

mod cli;
pub(crate) use cli::CliBuilder;

fn building() -> AvatarBuild {
    AvatarBuild {
        state: BUILDING_STATE.to_owned(),
        failure: None,
        package_hash: None,
        files: None,
    }
}

pub(crate) fn none() -> AvatarBuild {
    AvatarBuild {
        state: NONE.to_owned(),
        failure: None,
        package_hash: None,
        files: None,
    }
}

fn failed(kind: &str) -> AvatarBuild {
    AvatarBuild {
        state: FAILED.to_owned(),
        failure: Some(kind_named(kind).to_owned()),
        package_hash: None,
        files: None,
    }
}

/// Whether the avatar's build is running.
pub(crate) fn is_building(avatar: &soyeht_protocol::Avatar) -> bool {
    avatar
        .build
        .as_ref()
        .is_some_and(|build| build.state == BUILDING_STATE)
}

/// `avatar.build`: starts the build of the avatar's package from a folder of frames.
pub(crate) fn avatar_build(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let request: AvatarBuildParams = model::typed_params(params)?;
    let avatar = stored_avatar(core, &request.avatar_id)?;
    if is_building(&avatar) {
        return Err(errors::pane_busy(
            "A build of this avatar is already running",
        ));
    }
    let frames = PathBuf::from(&request.frames_folder);
    if !frames.is_absolute() {
        return Err(errors::invalid("The frames folder is an absolute path"));
    }
    let frames = match soyeht_platform::fs::canonicalize(&frames) {
        Ok(path) if path.is_dir() => path,
        _ => return Err(errors::invalid("The frames folder is not a folder")),
    };
    let started = changed_with(&avatar, building());
    let result = model::to_value(&AvatarBuildResult {
        avatar: started.clone(),
    })?;
    let event = changed(&started)?;
    core.mutate(connection, method::AVATAR_BUILD, params, |tx| {
        library::set_build_in(tx, &started.avatar_id, &building())?;
        Ok((result.clone(), vec![event]))
    })?;
    start(core, &avatar.avatar_id, frames);
    Ok(result)
}

fn changed_with(avatar: &soyeht_protocol::Avatar, build: AvatarBuild) -> soyeht_protocol::Avatar {
    soyeht_protocol::Avatar {
        build: Some(build),
        ..avatar.clone()
    }
}

/// Starts the job that builds. A job that cannot start fails the build at once.
fn start(core: &mut Core, avatar_id: &str, frames: PathBuf) {
    let directory = avatar_directory(core, avatar_id);
    let job = BuildJob {
        data: core.directory.clone(),
        source: directory.join(super::SOURCE_FILE),
        frames,
        out: directory.join(BUILDING),
        progress_file: directory.join(PROGRESS_FILE),
    };
    let builder = core
        .hooks
        .avatar_builder()
        .unwrap_or_else(|| Arc::new(CliBuilder::default()));
    let posts = core.posts();
    let id = avatar_id.to_owned();
    let (worker_id, applied_id) = (id.clone(), id.clone());
    // A key of its own: one that failed is held back for a while, and a build must not be.
    let key = format!("avatar-build:{id}:{}", Uuid::new_v4());
    core.background.run_alone(&key);
    let started = core.spawn_background(
        key,
        move || Ok(run(builder.as_ref(), &job, &directory, &worker_id, &posts)),
        move |core, finished| {
            let build = match finished {
                Ok(Ok(report)) => AvatarBuild {
                    state: READY.to_owned(),
                    failure: None,
                    package_hash: Some(report.hash),
                    files: Some(report.files),
                },
                Ok(Err(kind)) => failed(kind),
                Err(error) => {
                    soyeht_platform::log::failure("engine.avatar_build_job_failed", &error);
                    failed("build_failed")
                }
            };
            finish(core, &applied_id, build)
        },
    );
    if let Err(error) = started {
        soyeht_platform::log::failure("engine.avatar_build_not_started", &error);
        if let Err(error) = finish(core, &id, failed("build_failed")) {
            soyeht_platform::log::failure("engine.avatar_build_not_recorded", &error);
        }
    }
}

/// The work of the job, off the lock: the build, the check of what it made, and the move of the
/// package into place.
fn run(
    builder: &dyn AvatarBuilder,
    job: &BuildJob,
    directory: &Path,
    avatar_id: &str,
    posts: &crate::offload::Posts,
) -> std::result::Result<BuildReport, &'static str> {
    // The package of an earlier build goes at once: the state says `building`, and a build that
    // fails leaves none.
    remove(&directory.join(PACKAGE));
    remove(&job.out);
    remove(&job.progress_file);
    let posted = AtomicU32::new(0);
    let post = |step: Step| {
        let number = posted.fetch_add(1, Ordering::Relaxed);
        let params = json!({
            "avatarId": avatar_id,
            "stage": step.stage,
            "done": step.done,
            "total": step.total,
        });
        posts.post(
            format!("avatar-build-progress:{avatar_id}:{number}"),
            move |core| core.transient_event(event::AVATAR_BUILD_PROGRESS, params),
        );
    };
    let outcome = builder.build(job, &mut |step| post(step));
    remove(&job.progress_file);
    let report = match outcome {
        Ok(report) => report,
        Err(kind) => {
            remove(&job.out);
            return Err(kind);
        }
    };
    if let Err(kind) = verify(&job.out, &report) {
        remove(&job.out);
        return Err(kind);
    }
    let package = directory.join(PACKAGE);
    if let Err(error) = fs::rename(&job.out, &package) {
        soyeht_platform::log::failure("engine.avatar_package_not_placed", &error);
        remove(&job.out);
        return Err("build_failed");
    }
    Ok(report)
}

fn remove(path: &Path) {
    let removed = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    if let Err(error) = removed
        && error.kind() != std::io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("engine.avatar_build_cleanup_failed", &error);
    }
}

/// Reads every file the program listed back and checks its size and its SHA-256: the engine does
/// not publish a package it has not seen whole.
fn verify(out: &Path, report: &BuildReport) -> std::result::Result<(), &'static str> {
    let plain = |path: &str| {
        !path.is_empty()
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    };
    let listed = report.files.len();
    if report.hash.len() != 64
        || listed == 0
        || listed > soyeht_avatar::MAX_FILES + 1
        || !report.files.iter().any(|f| f.path == "avatar.json")
    {
        return Err("package");
    }
    for file in &report.files {
        if !plain(&file.path) {
            return Err("package");
        }
        let bytes = read_regular_under(out, Path::new(&file.path), MAX_FILE_BYTES)
            .map_err(|_| "package")?;
        if bytes.len().to_string() != file.bytes || hex_digest(&bytes) != file.sha256 {
            return Err("package");
        }
    }
    Ok(())
}

/// Records how the build ended (under the lock) and tells the clients. An avatar that was deleted
/// meanwhile has nothing to record: its folder goes with it.
fn finish(core: &mut Core, avatar_id: &str, build: AvatarBuild) -> Result<()> {
    let Some(avatar) = library::get(&core.store, avatar_id).map_err(errors::storage)? else {
        return Ok(());
    };
    let updated = changed_with(&avatar, build.clone());
    let event = changed(&updated)?;
    engine_change(core, method::AVATAR_BUILD, event, |tx| {
        library::set_build_in(tx, avatar_id, &build).map(drop)
    })
}

/// Fails the builds a stop of the engine cut short, with the kind `interrupted`. It runs as the
/// engine opens, before any client is connected.
pub(crate) fn interrupt_builds(core: &mut Core) {
    let stuck = match library::list(&core.store) {
        Ok(all) => all.into_iter().filter(is_building).collect::<Vec<_>>(),
        Err(error) => {
            soyeht_platform::log::failure(
                "engine.avatar_build_sweep_failed",
                &errors::storage(error),
            );
            return;
        }
    };
    for avatar in stuck {
        if let Err(error) = finish(core, &avatar.avatar_id, failed("interrupted")) {
            soyeht_platform::log::failure("engine.avatar_build_sweep_failed", &error);
        }
        remove(&avatar_directory(core, &avatar.avatar_id).join(BUILDING));
    }
}

/// `avatar.package.read`: a range of one file of the ready package, as an attachment.
pub(crate) fn package_read(core: &Core, params: &Value) -> Result<Outcome> {
    let request: AvatarPackageReadParams = model::typed_params(params)?;
    let avatar = stored_avatar(core, &request.avatar_id)?;
    let build = avatar
        .build
        .filter(|build| build.state == READY)
        .ok_or_else(|| errors::not_found("The avatar has no package"))?;
    if build.package_hash.as_deref() != Some(request.package_hash.as_str()) {
        return Err(errors::stale_version(
            "The avatar's package is not the one that was read",
        ));
    }
    let file = build
        .files
        .iter()
        .flatten()
        .find(|file| file.path == request.path)
        .ok_or_else(|| errors::not_found("The package has no such file"))?;
    let (offset, length) = (request.offset.parse::<u64>(), request.length.parse::<u64>());
    let (Ok(offset), Ok(length)) = (offset, length) else {
        return Err(errors::invalid("`offset` and `length` are numbers"));
    };
    let payload = limits::ATTACHMENT_PAYLOAD_BYTES as u64;
    if length == 0 || length > payload {
        return Err(errors::invalid(format!(
            "A read is between 1 and {payload} bytes"
        )));
    }
    let package = avatar_directory(core, &request.avatar_id).join(PACKAGE);
    let all =
        read_regular_under(&package, Path::new(&file.path), MAX_FILE_BYTES).map_err(errors::io)?;
    let size = all.len() as u64;
    if offset >= size {
        return Err(errors::invalid(
            "The read starts at or past the end of the file",
        ));
    }
    let end = size.min(offset + length);
    let bytes = all[offset as usize..end as usize].to_vec();
    let reference = AttachmentRef {
        attachment_id: Uuid::new_v4().to_string(),
        mime_type: if file.path.ends_with(".png") {
            "image/png"
        } else {
            "application/json"
        }
        .to_owned(),
        name: file
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&file.path)
            .to_owned(),
        bytes: bytes.len().to_string(),
    };
    let result = model::to_value(&AvatarPackageReadResult {
        avatar_id: request.avatar_id,
        package_hash: request.package_hash,
        path: request.path,
        offset: offset.to_string(),
        size: size.to_string(),
        data: reference.clone(),
    })?;
    Ok(Outcome::Attachment {
        result,
        reference,
        bytes,
    })
}
