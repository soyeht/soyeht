//! Building an avatar's package, and reading it back (ADR 0166 slice 9b, contract 19 section 7).
//!
//! `avatar.build` takes a folder of frames on the engine's computer and starts the build as a
//! background job of its own: the program is `soyeht-avatar-build`, which the engine ships next to
//! itself, run by the bounded runner with a deadline, so the ONNX runtime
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

use super::{
    avatar_directory, changed, engine_change,
    models::{READ_TIMEOUT, builder_of},
    stored_avatar,
};
use crate::{
    avatar_builder::{AvatarBuilder, BuildJob, BuildReport, FramesJob, Step},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    immutable_file::hex_digest,
    model,
    offload::Offload,
};
use serde_json::Value;
use soyeht_platform::fs::{read_regular_range_under, read_regular_under};
use soyeht_protocol::{
    AttachmentRef, AvatarBuild, AvatarBuildParams, AvatarBuildProgressEvent, AvatarBuildResult,
    AvatarFramesGenerateParams, AvatarPackageReadParams, AvatarPackageReadResult, avatar_build,
    event, limits, method,
};
use soyeht_store::avatars as library;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;

const PACKAGE: &str = "package";
const BUILDING: &str = "package.building";
/// The folder the frames of a build are made in, which is removed when the build ends.
const FRAMES: &str = "frames.building";
/// The progress file of a build is `build-progress-<id>.json`, with the id of the build, so a program
/// that outlived its build writes to a file no later build reads.
const PROGRESS_PREFIX: &str = "build-progress-";
/// The most a file of a package may be: the loader's own limit.
const MAX_FILE_BYTES: u64 = soyeht_avatar::MAX_FILE_BYTES;

/// The kind of the contract's list that a program's word names, or `build_failed` for any other
/// (`x-avatarBuild` of `protocol.json`: the program reports its own, the engine finds the rest).
pub(crate) fn kind_named(word: &str) -> &'static str {
    avatar_build::FAILURES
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
        state: avatar_build::STATE_BUILDING.to_owned(),
        failure: None,
        package_hash: None,
        files: None,
    }
}

pub(crate) fn none() -> AvatarBuild {
    AvatarBuild {
        state: avatar_build::STATE_NONE.to_owned(),
        failure: None,
        package_hash: None,
        files: None,
    }
}

fn failed(kind: &str) -> AvatarBuild {
    AvatarBuild {
        state: avatar_build::STATE_FAILED.to_owned(),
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
        .is_some_and(|build| build.state == avatar_build::STATE_BUILDING)
}

/// `avatar.build`: starts the build of the avatar's package from a folder of frames.
pub(crate) fn avatar_build(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: AvatarBuildParams = model::typed_params(params)?;
    let frames = PathBuf::from(&request.frames_folder);
    if !frames.is_absolute() {
        return Err(errors::invalid("The frames folder is an absolute path"));
    }
    let frames = match soyeht_platform::fs::canonicalize(&frames) {
        Ok(path) if path.is_dir() => path,
        _ => return Err(errors::invalid("The frames folder is not a folder")),
    };
    prepare(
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
) -> Result<Outcome> {
    let request: AvatarFramesGenerateParams = model::typed_params(params)?;
    let made = Frames::Made {
        provider: request.provider_id,
        endpoint: request.endpoint,
        model: request.model,
        seed_key: request.idempotency_key,
    };
    prepare(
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

/// One build at a time: it is CPU work of seconds, and a second would only slow the first. A key
/// that is held back (a job of it failed to apply a moment ago) would drop the job without a word.
fn refuse_when_busy(core: &Core, avatar_id: &str) -> Result<()> {
    let avatars = library::list(&core.store).map_err(errors::storage)?;
    if avatars.iter().any(is_building) {
        return Err(errors::pane_busy("A build is already running"));
    }
    if !core.background.accepts(&job_key(avatar_id)) {
        soyeht_platform::log::event("engine.avatar_build_not_started", &[("kind", "held_back")]);
        return Err(errors::pane_busy(
            "A build for this avatar cannot start right now",
        ));
    }
    Ok(())
}

fn cannot_build(kind: &'static str) -> errors::Error {
    match kind {
        "unsupported" => {
            errors::platform_unsupported("This system is not supported for avatar builds")
        }
        "model_missing" => {
            errors::transition_refused("Install the face models before building an avatar")
        }
        "build_program_missing" => errors::internal("The avatar build program is missing"),
        "timed_out" => errors::internal("Reading the face models took too long"),
        other => errors::internal(format!("The avatar build cannot start ({other})")),
    }
}

/// Checks off the Core lock that the build can run here before recording `building`, so a refused
/// pre-check leaves any earlier build and package as they were.
fn prepare(
    core: &mut Core,
    connection: &str,
    called: &'static str,
    params: &Value,
    avatar_id: &str,
    frames: Frames,
) -> Result<Outcome> {
    stored_avatar(core, avatar_id)?;
    refuse_when_busy(core, avatar_id)?;
    let (builder, data) = (builder_of(core), core.directory.clone());
    let (connection, params, avatar_id) =
        (connection.to_owned(), params.clone(), avatar_id.to_owned());
    Ok(Outcome::Offload(Offload::new(
        "Reading the face models took too long",
        READ_TIMEOUT,
        move || Ok(retry::can_build(builder.as_ref(), &data)),
        move |core, ready| {
            if let Err(kind) = ready? {
                return Err(cannot_build(kind));
            }
            begin(core, &connection, called, &params, &avatar_id, frames).map(Outcome::Reply)
        },
    )))
}

/// Records the build as running, tells the clients, and starts the job when the mutation was
/// actually applied (not replayed from an earlier idempotency receipt).
fn begin(
    core: &mut Core,
    connection: &str,
    called: &str,
    params: &Value,
    avatar_id: &str,
    frames: Frames,
) -> Result<Value> {
    let avatar = stored_avatar(core, avatar_id)?;
    refuse_when_busy(core, avatar_id)?;
    let before = avatar.build.clone().unwrap_or_else(none);
    let started = changed_with(&avatar, building());
    let result = model::to_value(&AvatarBuildResult {
        avatar: started.clone(),
    })?;
    let event = changed(&started)?;
    let mut applied = false;
    let mutation = core.mutate(connection, called, params, |tx| {
        library::set_build_in(tx, &started.avatar_id, &building())?;
        applied = true;
        Ok((result, vec![event]))
    })?;
    if applied {
        start(core, &avatar.avatar_id, frames, before)?;
    }
    Ok(mutation.result)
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

/// Starts the job that builds. A job that cannot start restores the earlier build and returns the
/// error, since the old package was never cleared.
fn start(core: &mut Core, avatar_id: &str, frames: Frames, before: AvatarBuild) -> Result<()> {
    let directory = avatar_directory(core, avatar_id);
    let id = Uuid::new_v4();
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
        out: directory.join(format!("{BUILDING}-{id}")),
        progress_file: directory.join(format!("{PROGRESS_PREFIX}{id}.json")),
    };
    let builder = builder_of(core);
    let posts = core.posts();
    let id = avatar_id.to_owned();
    let (worker_id, applied_id) = (id.clone(), id.clone());
    let key = job_key(avatar_id);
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
                    state: avatar_build::STATE_READY.to_owned(),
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
        record(core, &id, before);
        return Err(error);
    }
    Ok(())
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
    let placed = outcome.and_then(|report| place(directory, job, report));
    // Whatever was tried before, only the package stays.
    sweep(directory);
    placed
}

/// Checks the package the program made and puts it in its place.
fn place(
    directory: &Path,
    job: &BuildJob,
    report: BuildReport,
) -> std::result::Result<BuildReport, &'static str> {
    if let Err(reason) = verify(&job.out, &report) {
        soyeht_platform::log::event("engine.avatar_package_refused", &[("kind", reason)]);
        return Err("package");
    }
    if let Err(error) = fs::rename(&job.out, directory.join(PACKAGE)) {
        soyeht_platform::log::failure("engine.avatar_package_not_placed", &error);
        return Err("build_failed");
    }
    Ok(report)
}

/// Removes every folder a build made in the avatar's folder and every progress file: `package.building-<id>`, and the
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
        if unfinished.starts_with(BUILDING)
            || unfinished.starts_with(FRAMES)
            || name.starts_with(PROGRESS_PREFIX)
        {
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
    let mut entries = Vec::with_capacity(report.files.len());
    for file in &report.files {
        if !plain(&file.path) {
            return Err("path");
        }
        let entry = soyeht_avatar::Entry::from_wire(&file.path, &file.bytes, &file.sha256)
            .map_err(|error| error.kind())?;
        entries.push(entry);
    }
    soyeht_avatar::check_listing(&report.hash, &entries).map_err(|error| error.kind())?;
    for file in &report.files {
        let bytes = read_regular_under(out, Path::new(&file.path), MAX_FILE_BYTES)
            .map_err(|_| "unreadable")?;
        if bytes.len().to_string() != file.bytes {
            return Err("size");
        }
        if hex_digest(&bytes) != file.sha256 {
            return Err("sha256");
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
    }
}

/// `avatar.package.read`: a range of one file of the ready package, as an attachment.
pub(crate) fn package_read(core: &Core, params: &Value) -> Result<Outcome> {
    let request: AvatarPackageReadParams = model::typed_params(params)?;
    let avatar = stored_avatar(core, &request.avatar_id)?;
    let build = avatar
        .build
        .filter(|build| build.state == avatar_build::STATE_READY)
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
    // Only the range is read (at most one attachment payload), from the file opened without following
    // a link; the state and the hash were checked above. This one bounded read is still under the lock.
    let (size, bytes) = read_regular_range_under(
        &package,
        Path::new(&file.path),
        offset,
        length,
        MAX_FILE_BYTES,
    )
    .map_err(errors::io)?;
    if offset >= size {
        return Err(errors::invalid(
            "The read starts at or past the end of the file",
        ));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::AvatarPackageFile;
    use std::time::Duration;

    fn write_package(out: &Path, items: &[(&str, &[u8])]) -> BuildReport {
        fs::create_dir_all(out).unwrap();
        let files: Vec<AvatarPackageFile> = items
            .iter()
            .map(|(path, data)| {
                let target = out.join(path);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(&target, data).unwrap();
                AvatarPackageFile {
                    path: (*path).to_owned(),
                    bytes: data.len().to_string(),
                    sha256: hex_digest(data),
                }
            })
            .collect();
        let hash =
            soyeht_avatar::package_hash(files.iter().map(|f| (f.path.as_str(), f.sha256.as_str())));
        BuildReport { hash, files }
    }

    #[test]
    fn verify_refuses_listings_that_clients_reject() {
        let root = crate::test_paths::scratch_folder("avatar-verify");
        let ok = root.join("ok");
        let valid = write_package(&ok, &[("avatar.json", b"{}"), ("base.png", b"png")]);
        assert!(verify(&ok, &valid).is_ok());

        let big_pic = vec![0u8; 3 * 1024 * 1024];
        let big = root.join("big");
        let big_report = write_package(
            &big,
            &[
                ("avatar.json", b"{}"),
                ("a.png", &big_pic),
                ("b.png", &big_pic),
                ("c.png", &big_pic),
            ],
        );
        assert!(verify(&big, &big_report).is_err());

        let job = BuildJob {
            data: root.to_owned(),
            source: root.join("source.png"),
            frames: root.to_owned(),
            out: big,
            progress_file: root.join("progress.json"),
            ends_at: Instant::now() + Duration::from_secs(60),
        };
        assert_eq!(place(&root, &job, big_report).err(), Some("package"));
        assert!(!root.join(PACKAGE).exists());

        for (name, items) in [
            ("empty", vec![("avatar.json", &b"{}"[..]), ("a.png", b"")]),
            ("txt", vec![("avatar.json", &b"{}"[..]), ("note.txt", b"x")]),
            ("upper", vec![("avatar.json", &b"{}"[..]), ("A.PNG", b"x")]),
            (
                "case",
                vec![
                    ("avatar.json", &b"{}"[..]),
                    ("a.png", b"x"),
                    ("A.png", b"x"),
                ],
            ),
        ] {
            let dir = root.join(name);
            let report = write_package(&dir, &items);
            assert!(verify(&dir, &report).is_err(), "{name} should be refused");
        }
    }
}
