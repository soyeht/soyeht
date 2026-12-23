//! The disk half of `project.entry.delete` (ADR 0097). Removing a folder takes as long as what is in
//! it, and the trash as long as the volume, so it is a job on a thread of its own, off the Core lock.
//! It cannot be stopped half-way: it belongs to the engine and not to the request, and what follows
//! it (the tabs that close, the stored answer) is done when it ends, whether or not anybody still
//! waits for it.

use super::{disk_effects::OFFLOAD_SLACK, project_paths::ProjectRoot, project_tree::project_error};
use crate::{
    caller::Caller,
    core::Core,
    dispatch::Outcome,
    errors::{self, Error, Result},
    offload::Offload,
    streak::Streak,
};
use serde_json::Value;
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{
    ErrorKind, ProjectDeleteOutcome, ProjectEntryDeleteParams, RpcError, method,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How long a request waits for its delete. With the two waits for a save that may come before it
/// that is 11 s of the 12 s after which a client gives up. Only a wait that needs its slack too
/// (`OFFLOAD_SLACK`) can take longer.
const DELETE_WAIT: Duration = Duration::from_secs(8);

/// What the delete ended with, for every request that waits for it.
type Answer = Arc<OnceLock<std::result::Result<Value, RpcError>>>;

/// A delete that has started and whose end is not applied yet.
pub(crate) struct ProjectDelete {
    /// The entry, as `place_of` gives it: two workspaces on one folder meet here.
    place: PathBuf,
    pub(super) workspace_id: String,
    pub(super) path: String,
    pub(super) caller: Caller,
    answer: Answer,
}

impl ProjectDelete {
    fn job(&self) -> String {
        format!("editor.delete:{}", self.place.display())
    }

    fn covers(&self, place: &Path) -> bool {
        place.starts_with(&self.place) || self.place.starts_with(place)
    }
}

/// Where `path` is, to compare with other places, by the workspace's folder `root` as it is stored.
/// It has no letter case: on many disks `Big` is `big`, and what goes there would go with it.
fn place_of(root: &Path, path: &str) -> PathBuf {
    root.join(path).to_string_lossy().to_lowercase().into()
}

/// The deletes under way.
pub(crate) struct ProjectDeletes {
    running: Vec<ProjectDelete>,
    failures: Streak,
}

impl Default for ProjectDeletes {
    fn default() -> Self {
        Self {
            running: Vec::new(),
            failures: Streak::once(),
        }
    }
}

impl ProjectDeletes {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    fn take(&mut self, job: &str) -> Option<ProjectDelete> {
        let index = self.running.iter().position(|it| it.job() == job)?;
        Some(self.running.remove(index))
    }
}

/// Refuses a request that would change `path` while a delete of it, of a folder above it or of
/// something in it runs: what the request made there would go with the rest.
pub(super) fn refuse_while_deleting(core: &mut Core, workspace_id: &str, path: &str) -> Result<()> {
    let place = place_of(&core.workspace_root(workspace_id)?, path);
    let running = core
        .project_deletes()
        .running
        .iter()
        .find(|it| it.covers(&place));
    running.map_or(Ok(()), |it| {
        Err(errors::stale_version(format!(
            "{} is being deleted; try again when it is gone",
            it.path
        )))
    })
}

/// The wait for the delete that `caller` has already started with this same request.
pub(super) fn join(core: &mut Core, caller: &Caller) -> Result<Option<Outcome>> {
    for running in &core.project_deletes().running {
        if running.caller.repeats(caller)? {
            let (path, answer) = (running.path.clone(), Arc::clone(&running.answer));
            let job = running.job();
            return wait_for(core, &job, path, answer).map(Some);
        }
    }
    Ok(None)
}

pub(super) fn start(
    core: &mut Core,
    caller: Caller,
    request: ProjectEntryDeleteParams,
    path: String,
) -> Result<Outcome> {
    let root = core.workspace_root(&request.workspace_id)?;
    let deletion = ProjectDelete {
        place: place_of(&root, &path),
        workspace_id: request.workspace_id,
        path: path.clone(),
        caller,
        answer: Answer::default(),
    };
    let (job, answer) = (deletion.job(), Arc::clone(&deletion.answer));
    let (hooks, entry) = (Arc::clone(&core.hooks), path.clone());
    let permanent = request.permanent == Some(true);
    if !core.background.accepts(&job) {
        // Its thread could not start a moment ago; a job that is not taken would never end.
        return Err(errors::internal("The delete could not start"));
    }
    core.background.run_alone(&job);
    core.project_deletes().running.push(deletion);
    let ended = job.clone();
    let started = core.spawn_background(
        job.clone(),
        move || {
            hooks.before_disk_work(method::PROJECT_ENTRY_DELETE);
            delete(&root, &entry, permanent)
        },
        move |core, outcome| {
            finish(core, &ended, outcome);
            Ok(())
        },
    );
    if let Err(error) = started {
        core.project_deletes().take(&job);
        return Err(error);
    }
    wait_for(core, &job, path, answer)
}

/// The answer to a request once the delete of `job` ends. One that takes longer goes on, and the
/// request says so. The requests behind it on the connection do not wait for it (ADR 0095).
fn wait_for(core: &Core, job: &str, path: String, answer: Answer) -> Result<Outcome> {
    let Some(done) = core.background.done_of(job) else {
        return answered(&path, &answer);
    };
    let wait = Offload::new(
        "The delete has not ended",
        DELETE_WAIT + OFFLOAD_SLACK,
        move || Ok(done.wait(DELETE_WAIT)),
        move |core, _| {
            core.apply_background();
            answered(&path, &answer)
        },
    );
    Ok(Outcome::Offload(wait.concurrent()))
}

fn finish(core: &mut Core, job: &str, outcome: Result<ProjectDeleteOutcome>) {
    let Some(deletion) = core.project_deletes().take(job) else {
        return;
    };
    let result = outcome.and_then(|outcome| core.record_delete(&deletion, outcome));
    let failures = &mut core.project_deletes().failures;
    match &result {
        Ok(_) => {
            failures.succeed();
        }
        // An entry that is gone already is no failure of the engine's.
        Err(error) if errors::kind(error) == ErrorKind::NotFound => {}
        // Nobody may be waiting for the answer any more.
        Err(error) if failures.fail(&error.failure_kind()) => {
            log::failure("engine.project_delete_failed", error);
        }
        Err(_) => {}
    }
    deletion.answer.get_or_init(|| result.map_err(errors::wire));
}

fn answered(path: &str, answer: &Answer) -> Result<Outcome> {
    match answer.get() {
        Some(Ok(result)) => Ok(Outcome::Reply(result.clone())),
        Some(Err(error)) => Err(Error::RecordedRpc(error.clone())),
        None => Err(errors::stale_version(format!(
            "{path} is still being deleted; the project panel shows when it is gone"
        ))),
    }
}

/// Deletes the entry for good, or moves it to the system trash; without a trash nothing changes and
/// the person is asked first.
fn delete(root: &Path, path: &str, permanent: bool) -> Result<ProjectDeleteOutcome> {
    let project = ProjectRoot::open(root).map_err(errors::workspace_root)?;
    if permanent {
        project.remove(path).map_err(project_error)?;
        return Ok(ProjectDeleteOutcome::Deleted);
    }
    match project.trash(path) {
        Ok(()) => Ok(ProjectDeleteOutcome::Trashed),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            Ok(ProjectDeleteOutcome::NeedsConfirmation)
        }
        Err(error) => Err(project_error(error)),
    }
}
