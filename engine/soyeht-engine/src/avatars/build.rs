//! Building an avatar's package, and reading it back (ADR 0166 slice 9b, contract 19 section 7).
//!
//! `avatar.build` takes a folder of frames on the engine's computer and starts the build as a
//! background job of its own: the program is the `soyeht` command line the engine ships next to
//! itself (`soyeht avatar build`), run by the bounded runner with a deadline, so the ONNX runtime
//! never loads into the engine and a crash of it cannot take the engine down. The Core lock is held
//! for the two changes of state only (to `building`, then to `ready` or `failed`), never while the
//! build runs. The build writes its package into a folder of its own, `<avatar>/package.building-<id>`, and the finished
//! package replaces `<avatar>/package` only after every file was read back and checked against the
//! hash and the SHA-256 the program reported, so the package a client reads is whole or is not there.
//!
//! - **State**: `Avatar.build` (`none`, `building`, `ready`, `failed`); a failure is a stable kind
//!   and never a message. An engine that stops while a build runs fails it with the kind
//!   `interrupted` when it starts again, so `building` is only ever a build that is running. The
//!   engine builds one avatar at a time, and an avatar that is being built is not deleted.
//! - **Progress**: `avatar.build.progress`, not durable, one event for each step the program
//!   reports in its progress file, which a thread of the job reads while the program runs.
//! - **Reading**: `avatar.package.read` answers a range of one file of a ready package as an
//!   attachment, under the hash the caller read, so a phone that fetches the package never mixes
//!   two builds.

use super::{avatar_directory, changed, engine_change, stored_avatar};
use crate::{
    avatar_builder::{AvatarBuilder, BuildJob, BuildReport, FramesJob, Step},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    immutable_file::hex_digest,
    model,
};
use serde_json::Value;
use soyeht_platform::fs::read_regular_under;
use soyeht_protocol::{
    AttachmentRef, AvatarBuild, AvatarBuildParams, AvatarBuildProgressEvent, AvatarBuildResult,
    AvatarFramesGenerateParams, AvatarPackageReadParams, AvatarPackageReadResult, event, limits,
    method,
};
use soyeht_store::avatars as library;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use uuid::Uuid;

const PACKAGE: &str = "package";
const BUILDING: &str = "package.building";
/// The folder the frames of a build are made in, which is removed when the build ends.
const FRAMES: &str = "frames.building";
const PROGRESS_FILE: &str = "build-progress.json";
/// The most a file of a package may be: the loader's own limit.
const MAX_FILE_BYTES: u64 = soyeht_avatar::MAX_FILE_BYTES;

/// The states of a build.
const NONE: &str = "none";
const BUILDING_STATE: &str = "building";
const READY: &str = "ready";
const FAILED: &str = "failed";

/// The kinds a failure may have, which the contract lists. The build's program reports the first
/// sixteen (`soyeht_avatar_build::Error::KINDS`) and the frame program the provider's and the
/// picture's (`soyeht_image::Error::kind`); the engine itself finds the rest.
pub(crate) const FAILURE_KINDS: [&str; 26] = [
    "missing_frame",
    "frame_size",
    "no_face",
    "face_too_small",
    "face_too_large",
    "lips_outside",
    "out_not_empty",
    "face_near_edge",
    "model_missing",
    "model_checksum",
    "model_download",
    "package",
    "picture",
    "runtime",
    "unsupported",
    "io",
    "build_program_missing",
    "build_failed",
    "timed_out",
    "interrupted",
    "provider_unknown",
    "provider_settings",
    "provider_key",
    "provider_unreachable",
    "provider_failed",
    "picture_size",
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
pub(super) mod frames;
pub(crate) mod retry;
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
    let frames = PathBuf::from(&request.frames_folder);
    if !frames.is_absolute() {
        return Err(errors::invalid("The frames folder is an absolute path"));
    }
    let frames = match soyeht_platform::fs::canonicalize(&frames) {
        Ok(path) if path.is_dir() => path,
        _ => return Err(errors::invalid("The frames folder is not a folder")),
    };
    begin(
        core,
        connection,
        method::AVATAR_BUILD,
        params,
        &request.avatar_id,
        Frames::Folder(frames),
    )
}

/// `avatar.frames.generate`: makes the frames of the avatar's package from its source picture with an
/// image provider of the catalogue, then builds the package from them.
pub(crate) fn avatar_frames_generate(
    core: &mut Core,
    connection: &str,
    params: &Value,
) -> Result<Value> {
    let request: AvatarFramesGenerateParams = model::typed_params(params)?;
    let made = Frames::Made {
        provider: request.provider_id,
        endpoint: request.endpoint,
        model: request.model,
        seed_key: request.idempotency_key,
    };
    begin(
        core,
        connection,
        method::AVATAR_FRAMES_GENERATE,
        params,
        &request.avatar_id,
        made,
    )
}

/// What the job answers: the report of the package it built, or the stable kind it failed with.
type Finished = std::result::Result<BuildReport, &'static str>;

/// Where the frames of a build come from.
enum Frames {
    /// A folder of the engine's computer that holds them.
    Folder(PathBuf),
    /// The image provider edits the source picture to make them.
    Made {
        provider: String,
        endpoint: Option<String>,
        model: Option<String>,
        /// What the seeds of the pictures are made from: the request's idempotency key.
        seed_key: String,
    },
}

/// Records the build as running, tells the clients, and starts the job.
fn begin(
    core: &mut Core,
    connection: &str,
    called: &str,
    params: &Value,
    avatar_id: &str,
    frames: Frames,
) -> Result<Value> {
    let avatar = stored_avatar(core, avatar_id)?;
    // One build at a time: it is CPU work of seconds, and a second would only slow the first.
    if library::list(&core.store)
        .map_err(errors::storage)?
        .iter()
        .any(is_building)
    {
        return Err(errors::pane_busy("A build is already running"));
    }
    let started = changed_with(&avatar, building());
    let result = model::to_value(&AvatarBuildResult {
        avatar: started.clone(),
    })?;
    let event = changed(&started)?;
    core.mutate(connection, called, params, |tx| {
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

/// The key of the job that builds for an avatar.
fn job_key(avatar_id: &str) -> String {
    format!("avatar-build:{avatar_id}")
}

/// Starts the job that builds. A job that cannot start fails the build at once.
fn start(core: &mut Core, avatar_id: &str, frames: Frames) {
    let directory = avatar_directory(core, avatar_id);
    let ends_at = Instant::now() + retry::JOB_DEADLINE;
    let (frames, made) = match frames {
        Frames::Folder(folder) => (folder, None),
        Frames::Made {
            provider,
            endpoint,
            model,
            seed_key,
        } => {
            let out = directory.join(format!("{FRAMES}-{}", Uuid::new_v4()));
            let job = FramesJob {
                ends_at,
                seed_key,
                data: core.directory.clone(),
                source: directory.join(super::SOURCE_FILE),
                out: out.clone(),
                provider,
                endpoint,
                model,
                takes_seed: Default::default(),
            };
            (out, Some(job))
        }
    };
    let job = BuildJob {
        ends_at,
        data: core.directory.clone(),
        source: directory.join(super::SOURCE_FILE),
        frames,
        out: directory.join(format!("{BUILDING}-{}", Uuid::new_v4())),
        progress_file: directory.join(PROGRESS_FILE),
    };
    let builder = core
        .hooks
        .avatar_builder()
        .unwrap_or_else(|| Arc::new(CliBuilder::default()));
    let posts = core.posts();
    let id = avatar_id.to_owned();
    let (worker_id, applied_id) = (id.clone(), id.clone());
    let key = job_key(avatar_id);
    // A key that is held back (a job of it failed to apply a moment ago) would drop the job without
    // a word, and the state would say `building` for ever.
    if !core.background.accepts(&key) {
        soyeht_platform::log::event("engine.avatar_build_not_started", &[("kind", "held_back")]);
        record(core, &id, failed("build_failed"));
        return;
    }
    core.background.run_alone(&key);
    let started = core.spawn_background(
        key,
        move || {
            Ok(run(
                builder.as_ref(),
                (&job, made.as_ref()),
                &directory,
                &worker_id,
                &posts,
            ))
        },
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
            // Recorded or logged, never an error of the job: a job that failed to apply would hold
            // its key back and keep a record of it for ever.
            record(core, &applied_id, build);
            Ok(())
        },
    );
    if let Err(error) = started {
        soyeht_platform::log::failure("engine.avatar_build_not_started", &error);
        record(core, &id, failed("build_failed"));
    }
}

/// `finish`, with a failure to record it logged.
fn record(core: &mut Core, avatar_id: &str, build: AvatarBuild) {
    if let Err(error) = finish(core, avatar_id, build) {
        soyeht_platform::log::failure("engine.avatar_build_not_recorded", &error);
    }
}

/// The work of the job, off the lock: the build, the check of what it made, and the move of the
/// package into place.
fn run(
    builder: &dyn AvatarBuilder,
    (job, made): (&BuildJob, Option<&FramesJob>),
    directory: &Path,
    avatar_id: &str,
    posts: &crate::offload::Posts,
) -> Finished {
    // The folder an earlier build left when the engine stopped goes at once. The package of an
    // earlier build goes when the job knows it can run (the models are installed): the state says
    // `building`, and a build that fails leaves none.
    sweep(directory);
    remove(&job.progress_file);
    let posted = std::sync::atomic::AtomicU32::new(0);
    let post = |step: Step| {
        let number = posted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let event = AvatarBuildProgressEvent {
            avatar_id: avatar_id.to_owned(),
            stage: step.stage,
            done: step.done,
            total: step.total,
        };
        let key = format!("avatar-build-progress:{avatar_id}:{number}");
        posts.post(key, move |core| {
            // A client that is not told is no reason to hold a key back: it is logged.
            let told = model::to_value(&event)
                .and_then(|params| core.transient_event(event::AVATAR_BUILD_PROGRESS, params));
            if let Err(error) = told {
                soyeht_platform::log::failure("engine.avatar_build_progress_not_sent", &error);
            }
            Ok(())
        });
    };
    // The frames are made first when the build asked for them, and are not kept: they are only what
    // the package is built from.
    let outcome = retry::produce(builder, job, made, &post, &|| {
        remove(&directory.join(PACKAGE))
    });
    if made.is_some() {
        remove(&job.frames);
    }
    remove(&job.progress_file);
    let report = match outcome {
        Ok(report) => report,
        Err(kind) => {
            remove(&job.out);
            return Err(kind);
        }
    };
    if let Err(reason) = verify(&job.out, &report) {
        soyeht_platform::log::event("engine.avatar_package_refused", &[("kind", reason)]);
        remove(&job.out);
        return Err("package");
    }
    let package = directory.join(PACKAGE);
    if let Err(error) = fs::rename(&job.out, &package) {
        soyeht_platform::log::failure("engine.avatar_package_not_placed", &error);
        remove(&job.out);
        return Err("build_failed");
    }
    Ok(report)
}

/// Removes every folder a build made in the avatar's folder: `package.building-<id>`, and the
/// `.package.building-<id>.building-<pid>` the program writes beside the one it was given before it
/// renames it. At the start of a build and when the engine starts, since a program that outlives
/// the engine may be writing in one until it ends.
fn sweep(directory: &Path) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                soyeht_platform::log::failure("engine.avatar_build_sweep_failed", &error);
            }
            return;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let unfinished = name.trim_start_matches('.');
        if unfinished.starts_with(BUILDING) || unfinished.starts_with(FRAMES) {
            remove(&entry.path());
        }
    }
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

/// Reads every file the program listed back and checks its size and its SHA-256, and that the hash
/// it reported is the hash of that listing: the engine does not publish a package it has not seen
/// whole. The reason it is refused is a fixed word, for the log.
pub(crate) fn verify(out: &Path, report: &BuildReport) -> std::result::Result<(), &'static str> {
    let plain = |path: &str| {
        !path.is_empty()
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    };
    let listed = report.files.len();
    if listed == 0 || listed > soyeht_avatar::MAX_FILES + 1 {
        return Err("file_count");
    }
    if !report
        .files
        .iter()
        .any(|f| f.path == soyeht_avatar::DOCUMENT)
    {
        return Err("no_document");
    }
    let mut paths: Vec<&str> = report.files.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    if paths.len() != listed {
        return Err("repeated_path");
    }
    for file in &report.files {
        if !plain(&file.path) {
            return Err("path");
        }
        let bytes = read_regular_under(out, Path::new(&file.path), MAX_FILE_BYTES)
            .map_err(|_| "unreadable")?;
        if bytes.len().to_string() != file.bytes {
            return Err("size");
        }
        if hex_digest(&bytes) != file.sha256 {
            return Err("sha256");
        }
    }
    let listing = report
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.sha256.as_str()));
    if soyeht_avatar::package_hash(listing) != report.hash {
        return Err("hash");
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

/// Fails the builds a stop of the engine cut short, with the kind `interrupted`, and removes what
/// they left: the folders of the build, the progress file and a package that was moved into place
/// a moment before the stop (the state never said `ready`). It runs as the engine opens, before any
/// client is connected.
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
        record(core, &avatar.avatar_id, failed("interrupted"));
        let directory = avatar_directory(core, &avatar.avatar_id);
        sweep(&directory);
        remove(&directory.join(PACKAGE));
        remove(&directory.join(PROGRESS_FILE));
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
