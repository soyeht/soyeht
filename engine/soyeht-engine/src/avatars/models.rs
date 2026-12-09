//! The face models of the engine's computer (ADR 0166 slice 9b, contract 19 section 9): what a
//! build needs besides the frames, the ONNX Runtime and the two face networks, and the install of
//! them, so that no client needs a terminal to make an avatar's face.
//!
//! `avatar.models.status` says what is installed and whether an install runs. `avatar.models.install`
//! starts the install as a background job of its own: the program is the `soyeht-avatar-build` that
//! ships next to the engine, which downloads each file, checks it against its pinned size and
//! SHA-256 and keeps it only then. Everything that takes time (reading what is installed, the
//! downloads) runs off the Core lock, the first as the work of a request (`Outcome::Offload`) and the
//! second as a background job; the lock is held to change the state of the install and to tell the
//! clients. The install is the person's: an agent gets `forbidden_role` like every avatar call.
//!
//! - **State** (`AvatarModelsStatus`): the models and whether each is installed, `installing`, and the
//!   `failure` kind of the last install. It lives in memory only: an install is only ever one that is
//!   running, so an engine that stops forgets it and a new one starts with nothing running.
//! - **Events** (not durable): `avatar.models.progress` for each step the program writes to its
//!   progress file, and `avatar.models.changed` with the whole status when an install starts and
//!   when it ends.

use super::build::kind_named;
use crate::{
    avatar_builder::{AvatarBuilder, ModelState, Step},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::{Offload, Posts},
};
use soyeht_protocol::{AvatarModel, AvatarModelsProgressEvent, AvatarModelsStatus, event, limits};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicU32, atomic::Ordering},
    time::Duration,
};

/// The key of the job that installs; one install runs at a time.
const JOB_KEY: &str = "avatar-models-install";
/// The file the program writes its steps to, in the data directory.
const PROGRESS_FILE: &str = "avatar-models-progress.json";
/// How long the reading of what is installed may take before the request is answered with an error.
const READ_TIMEOUT: Duration = Duration::from_secs(90);

/// Whether an install runs, and how the last one ended.
#[derive(Debug, Default)]
pub(crate) struct Installation {
    installing: bool,
    failure: Option<String>,
}

fn builder_of(core: &Core) -> Arc<dyn AvatarBuilder> {
    core.hooks
        .avatar_builder()
        .unwrap_or_else(|| Arc::new(super::build::CliBuilder::default()))
}

fn wire(model: ModelState) -> AvatarModel {
    AvatarModel {
        id: model
            .id
            .chars()
            .take(limits::AVATAR_BUILD_STAGE_CHARS)
            .collect(),
        bytes: model.bytes.map(|bytes| bytes.to_string()),
        installed: model.installed,
        reason: model.reason,
    }
}

/// The status the clients see: what the program read and what the engine knows of the install. A
/// program that could not say what is installed leaves the list empty and gives its kind as the
/// failure, unless an install has already failed.
fn status_of(
    core: &Core,
    listed: std::result::Result<Vec<ModelState>, &'static str>,
) -> AvatarModelsStatus {
    let installation = &core.avatar_models;
    let (models, unread) = match listed {
        Ok(models) => (models.into_iter().map(wire).collect(), None),
        Err(kind) => (Vec::new(), Some(kind_named(kind).to_owned())),
    };
    AvatarModelsStatus {
        models,
        installing: installation.installing,
        failure: if installation.installing {
            None
        } else {
            installation.failure.clone().or(unread)
        },
    }
}

fn tell(core: &Core, status: &AvatarModelsStatus) {
    let told = model::to_value(status)
        .and_then(|params| core.transient_event(event::AVATAR_MODELS_CHANGED, params));
    if let Err(error) = told {
        soyeht_platform::log::failure("engine.avatar_models_change_not_sent", &error);
    }
}

/// `avatar.models.status`: what is installed, read by the program off the lock.
pub(crate) fn avatar_models_status(core: &mut Core) -> Result<Outcome> {
    let (builder, data) = (builder_of(core), core.directory.clone());
    Ok(Outcome::Offload(
        Offload::new(
            "Reading the face models took too long",
            READ_TIMEOUT,
            move || Ok(builder.models(&data)),
            |core, listed| {
                let status = status_of(core, listed?);
                Ok(Outcome::Reply(model::to_value(&status)?))
            },
        )
        .concurrent(),
    ))
}

/// `avatar.models.install`: reads what is installed off the lock, then starts the install.
pub(crate) fn avatar_models_install(core: &mut Core) -> Result<Outcome> {
    if core.avatar_models.installing {
        return Err(errors::pane_busy("The face models are being installed"));
    }
    let (builder, data) = (builder_of(core), core.directory.clone());
    Ok(Outcome::Offload(Offload::new(
        "Reading the face models took too long",
        READ_TIMEOUT,
        {
            let (builder, data) = (Arc::clone(&builder), data.clone());
            move || Ok(builder.models(&data))
        },
        move |core, listed| {
            // Another request may have started one while this was reading.
            if core.avatar_models.installing {
                return Err(errors::pane_busy("The face models are being installed"));
            }
            core.avatar_models = Installation {
                installing: true,
                failure: None,
            };
            let status = status_of(core, listed?);
            tell(core, &status);
            let reply = model::to_value(&status)?;
            start(core, builder, data);
            Ok(Outcome::Reply(reply))
        },
    )))
}

/// Starts the job that installs. A job that cannot start ends the install at once.
fn start(core: &mut Core, builder: Arc<dyn AvatarBuilder>, data: PathBuf) {
    let posts = core.posts();
    let progress = data.join(PROGRESS_FILE);
    if !core.background.accepts(JOB_KEY) {
        soyeht_platform::log::event("engine.avatar_models_not_started", &[("kind", "held_back")]);
        end(core, Err("build_failed"), Err("build_failed"));
        return;
    }
    core.background.run_alone(JOB_KEY);
    let started = core.spawn_background(
        JOB_KEY.to_owned(),
        move || Ok(run(builder.as_ref(), &data, &progress, &posts)),
        move |core, finished| {
            match finished {
                Ok((installed, listed)) => end(core, installed, listed),
                Err(error) => {
                    soyeht_platform::log::failure("engine.avatar_models_job_failed", &error);
                    end(core, Err("build_failed"), Err("build_failed"));
                }
            }
            Ok(())
        },
    );
    if let Err(error) = started {
        soyeht_platform::log::failure("engine.avatar_models_not_started", &error);
        end(core, Err("build_failed"), Err("build_failed"));
    }
}

type Listed = std::result::Result<Vec<ModelState>, &'static str>;

/// The install ended: the state, and the clients are told with what is installed now.
fn end(core: &mut Core, installed: std::result::Result<(), &'static str>, listed: Listed) {
    core.avatar_models = Installation {
        installing: false,
        failure: installed.err().map(|kind| kind_named(kind).to_owned()),
    };
    let status = status_of(core, listed);
    tell(core, &status);
}

/// The work of the job, off the lock: the install, then what is installed.
fn run(
    builder: &dyn AvatarBuilder,
    data: &Path,
    progress: &Path,
    posts: &Posts,
) -> (std::result::Result<(), &'static str>, Listed) {
    remove(progress);
    let posted = AtomicU32::new(0);
    let post = |step: Step| {
        let number = posted.fetch_add(1, Ordering::Relaxed);
        let event = AvatarModelsProgressEvent {
            stage: step.stage,
            done: step.done,
            total: step.total,
        };
        let key = format!("avatar-models-progress:{number}");
        posts.post(key, move |core| {
            let told = model::to_value(&event)
                .and_then(|params| core.transient_event(event::AVATAR_MODELS_PROGRESS, params));
            if let Err(error) = told {
                soyeht_platform::log::failure("engine.avatar_models_progress_not_sent", &error);
            }
            Ok(())
        });
    };
    let installed = builder.install_models(data, progress, &post);
    remove(progress);
    (installed, builder.models(data))
}

fn remove(file: &Path) {
    if let Err(error) = fs::remove_file(file)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("engine.avatar_models_cleanup_failed", &error);
    }
}
