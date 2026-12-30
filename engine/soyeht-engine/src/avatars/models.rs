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
//! - **State** (`AvatarModelsStatus`): the models and whether each is installed, `installing` (the
//!   job's key is running) and the `failure` kind of the last install (kept with the job's key). It lives in
//!   memory only: an install is only ever one that is running, so an engine that stops forgets it and a
//!   new one starts with nothing running.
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
pub(crate) const JOB_KEY: &str = "avatar-models-install";
/// The file the program writes its steps to, in the data directory.
const PROGRESS_FILE: &str = "avatar-models-progress.json";
/// How long the reading of what is installed may take before the request is answered with an error.
pub(super) const READ_TIMEOUT: Duration = Duration::from_secs(90);

pub(super) fn builder_of(core: &Core) -> Arc<dyn AvatarBuilder> {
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
        // A stable word: one that is not is not said.
        reason: model.reason.filter(|reason| {
            !reason.is_empty() && reason.chars().count() <= limits::AVATAR_FAILURE_KIND_CHARS
        }),
    }
}

/// The status the clients see: what the program read, whether an install runs and how the last one
/// ended. A program that could not say what is installed leaves the list empty and gives its kind
/// as the failure, unless an install has already failed.
fn status_of(core: &Core, installing: bool, listed: Listed) -> AvatarModelsStatus {
    let (models, unread) = match listed {
        Ok(models) => (models.into_iter().map(wire).collect(), None),
        Err(kind) => (Vec::new(), Some(kind_named(kind))),
    };
    AvatarModelsStatus {
        models,
        installing,
        failure: if installing {
            None
        } else {
            core.background
                .last_failure(JOB_KEY)
                .or(unread)
                .map(str::to_owned)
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

/// `avatar.models.status`: what is installed, read by the program off the lock. An install that
/// started or ended while it was read made the answer older than what the clients were told, so it
/// is read again.
pub(crate) fn avatar_models_status(core: &mut Core) -> Result<Outcome> {
    let (builder, data) = (builder_of(core), core.directory.clone());
    // A job that started and ended while the status was read leaves `installing` as it was, and the
    // clients were told twice: the turns of the job are what shows it.
    let turns_then = core.background.turns(JOB_KEY);
    Ok(Outcome::Offload(
        Offload::new(
            "Reading the face models took too long",
            READ_TIMEOUT,
            move || Ok(builder.models(&data)),
            move |core, listed| {
                if core.background.turns(JOB_KEY) != turns_then {
                    return avatar_models_status(core);
                }
                let installing = core.background.is_active(JOB_KEY);
                let status = status_of(core, installing, listed?);
                Ok(Outcome::Reply(model::to_value(&status)?))
            },
        )
        .concurrent(),
    ))
}

fn refuse_when_busy(core: &Core) -> Result<()> {
    if core.background.is_active(JOB_KEY) {
        return Err(errors::pane_busy("The face models are being installed"));
    }
    if !core.background.accepts(JOB_KEY) {
        soyeht_platform::log::event("engine.avatar_models_not_started", &[("kind", "held_back")]);
        return Err(errors::pane_busy(
            "The face models install cannot start right now",
        ));
    }
    Ok(())
}

/// `avatar.models.install`: reads what is installed off the lock, then starts the install.
pub(crate) fn avatar_models_install(core: &mut Core) -> Result<Outcome> {
    refuse_when_busy(core)?;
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
            refuse_when_busy(core)?;
            let listed = listed?;
            let status = status_of(core, true, listed);
            let reply = model::to_value(&status)?;
            start(core, builder, data)?;
            if core.background.is_active(JOB_KEY) {
                core.background.remember_outcome(JOB_KEY, None);
                tell(core, &status);
            }
            Ok(Outcome::Reply(reply))
        },
    )))
}

/// Starts the job that installs.
fn start(core: &mut Core, builder: Arc<dyn AvatarBuilder>, data: PathBuf) -> Result<()> {
    let posts = core.posts();
    let progress = data.join(PROGRESS_FILE);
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
        return Err(error);
    }
    Ok(())
}

type Listed = std::result::Result<Vec<ModelState>, &'static str>;

/// The install ended: how it ended is remembered, and the clients are told with what is installed
/// now.
fn end(core: &mut Core, installed: std::result::Result<(), &'static str>, listed: Listed) {
    core.background
        .remember_outcome(JOB_KEY, installed.err().map(kind_named));
    let status = status_of(core, false, listed);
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
    // The program prints what is installed when it ends: that is read once, not asked for again.
    match installed {
        Ok(listed) => (Ok(()), Ok(listed)),
        Err(kind) => (Err(kind), builder.models(data)),
    }
}

fn remove(file: &Path) {
    if let Err(error) = fs::remove_file(file)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("engine.avatar_models_cleanup_failed", &error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(reason: Option<String>) -> Option<String> {
        wire(ModelState {
            id: "onnxruntime".into(),
            bytes: None,
            installed: false,
            reason,
        })
        .reason
    }

    #[test]
    fn a_reason_is_said_only_when_the_schema_takes_it() {
        assert_eq!(
            said(Some("unsupported".into())).as_deref(),
            Some("unsupported")
        );
        assert_eq!(said(Some(String::new())), None);
        let longest = "k".repeat(limits::AVATAR_FAILURE_KIND_CHARS);
        assert_eq!(said(Some(longest.clone())), Some(longest.clone()));
        assert_eq!(said(Some(format!("{longest}k"))), None);
        assert_eq!(said(None), None);
    }
}
