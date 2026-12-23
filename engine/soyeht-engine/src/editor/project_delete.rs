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
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{ProjectDeleteOutcome, ProjectEntryDeleteParams, RpcError, method};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How long a request waits for its delete. With the two waits for a save that may come before it, it
/// is answered before the 12 s after which a client gives up.
const DELETE_WAIT: Duration = Duration::from_secs(8);

/// What the delete ended with, for every request that waits for it.
type Answer = Arc<OnceLock<std::result::Result<Value, RpcError>>>;

/// A delete that has started and whose end is not applied yet.
pub(crate) struct ProjectDelete {
    /// The entry, by the workspace's folder as it is stored: two workspaces on one folder meet here.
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

impl Core {
    /// Refuses a request that would change `path` while a delete of it, of a folder above it or of
    /// something in it runs: what the request made there would go with the rest.
    pub(super) fn refuse_while_deleting(&mut self, workspace_id: &str, path: &str) -> Result<()> {
        let place = self.workspace_root(workspace_id)?.join(path);
        let running = self.project_deletes.iter().find(|it| it.covers(&place));
        running.map_or(Ok(()), |it| {
            Err(errors::stale_version(format!(
                "{} is being deleted; try again when it is gone",
                it.path
            )))
        })
    }

    /// The wait for the delete that `caller` has already started with this same request.
    pub(super) fn join_delete(&self, caller: &Caller) -> Result<Option<Outcome>> {
        for running in &self.project_deletes {
            if running.caller.repeats(caller)? {
                return self
                    .await_delete(running.job(), &running.path, &running.answer)
                    .map(Some);
            }
        }
        Ok(None)
    }

    pub(super) fn start_delete(
        &mut self,
        caller: Caller,
        request: ProjectEntryDeleteParams,
        path: String,
    ) -> Result<Outcome> {
        let root = self.workspace_root(&request.workspace_id)?;
        let deletion = ProjectDelete {
            place: root.join(&path),
            workspace_id: request.workspace_id,
            path: path.clone(),
            caller,
            answer: Answer::default(),
        };
        let (job, answer) = (deletion.job(), Arc::clone(&deletion.answer));
        let (hooks, entry) = (Arc::clone(&self.hooks), path.clone());
        let permanent = request.permanent == Some(true);
        if !self.background.accepts(&job) {
            // Its thread could not start a moment ago; a job that is not taken would never end.
            return Err(errors::internal("The delete could not start"));
        }
        self.background.run_alone(&job);
        self.project_deletes.push(deletion);
        let ended = job.clone();
        let started = self.spawn_background(
            job.clone(),
            move || {
                hooks.before_disk_work(method::PROJECT_ENTRY_DELETE);
                delete(&root, &entry, permanent)
            },
            move |core, outcome| {
                core.finish_delete(&ended, outcome);
                Ok(())
            },
        );
        if let Err(error) = started {
            self.project_deletes.retain(|it| it.job() != job);
            return Err(error);
        }
        self.await_delete(job, &path, &answer)
    }

    /// The answer to a request once the delete of `job` ends. One that takes longer goes on, and the
    /// request says so. The requests behind it on the connection do not wait for it (ADR 0095).
    fn await_delete(&self, job: String, path: &str, answer: &Answer) -> Result<Outcome> {
        let Some(done) = self.background.done_of(&job) else {
            return answered(path, answer);
        };
        let (path, answer) = (path.to_owned(), Arc::clone(answer));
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

    fn finish_delete(&mut self, job: &str, outcome: Result<ProjectDeleteOutcome>) {
        let Some(index) = self.project_deletes.iter().position(|it| it.job() == job) else {
            return;
        };
        let deletion = self.project_deletes.remove(index);
        let result = outcome.and_then(|outcome| self.record_delete(&deletion, outcome));
        if let Err(error) = &result {
            // Nobody may be waiting for the answer any more.
            log::failure("engine.project_delete_failed", error);
        }
        deletion.answer.get_or_init(|| result.map_err(errors::wire));
    }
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
