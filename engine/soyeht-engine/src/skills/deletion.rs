//! `skills.delete`: the folder of a skill can hold anything, so it is removed off the Core lock (ADR
//! 0079) as the work of the request. While that runs, nobody makes, writes or deletes that skill:
//! what they left there would go with the rest.

use super::{Scoped, skill_error};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
};
use serde_json::{Value, json};
use soyeht_protocol::{SkillsDeleteParams, SkillsDeleteResult, method};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Weak},
    time::Duration,
};

/// How long the request waits for its answer. The removal cannot be stopped and goes on after it.
const DELETE_WAIT: Duration = Duration::from_secs(60);

/// The skills being deleted, by their folder. The work of each delete owns the other end, so an
/// entry ends with the work, whether or not anybody still waits for the answer.
#[derive(Default)]
pub(super) struct Deletions(BTreeMap<PathBuf, Weak<()>>);

impl Deletions {
    fn begin(&mut self, folder: PathBuf) -> Arc<()> {
        self.0.retain(|_, running| running.strong_count() > 0);
        let running = Arc::new(());
        self.0.insert(folder, Arc::downgrade(&running));
        running
    }

    fn is_running(&self, folder: &PathBuf) -> bool {
        self.0
            .get(folder)
            .is_some_and(|running| running.strong_count() > 0)
    }
}

/// The folder of the skill `name`, to compare with others. It has no letter case: on many disks
/// `Review` is `review`.
fn folder(scoped: &Scoped, name: &str) -> PathBuf {
    let folder = scoped.store.root().join(name);
    folder.to_string_lossy().to_lowercase().into()
}

pub(super) fn refuse_while_deleting(core: &Core, scoped: &Scoped, name: &str) -> Result<()> {
    let deletions = &core.skill_watches.deletions;
    if deletions.is_running(&folder(scoped, name)) {
        return Err(errors::stale_version(format!(
            "The skill {name} is being deleted; try again when it is gone"
        )));
    }
    Ok(())
}

pub(super) fn delete(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: SkillsDeleteParams,
) -> Result<Outcome> {
    let scoped = core.skills_in(request.workspace_id.as_deref())?;
    refuse_while_deleting(core, &scoped, &request.name)?;
    let folder = folder(&scoped, &request.name);
    let running = core.skill_watches.deletions.begin(folder);
    let (hooks, name) = (Arc::clone(&core.hooks), request.name.clone());
    let (connection, params) = (connection.to_owned(), params.clone());
    let offload = Offload::new(
        "The skill is still being deleted",
        DELETE_WAIT,
        move || {
            let _running = running;
            hooks.before_disk_work(method::SKILLS_DELETE);
            scoped.store.delete(&name).map_err(skill_error)
        },
        move |core, removed| {
            removed?;
            let result = json!(SkillsDeleteResult {
                name: request.name,
                removed: true,
            });
            core.record_skill_change(&connection, method::SKILLS_DELETE, &params, result)
                .map(Outcome::Reply)
        },
    );
    // What is behind it on the connection goes on (ADR 0095): a change of this skill is refused.
    Ok(Outcome::Offload(offload.concurrent()))
}
