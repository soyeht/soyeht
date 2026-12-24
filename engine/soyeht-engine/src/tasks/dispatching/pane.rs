//! What the pane of a dispatch needs before it starts.

use super::{
    required_harness,
    retry::{self, Step},
};
use crate::{
    agents::{
        mode_ceiling::ModeCeiling,
        registry::{self, PreparedHarness},
        state::State,
    },
    core::Core,
    errors::Result,
    model::{self, PaneSetup as _, StoredPane},
    screen::Screen,
};
use soyeht_protocol::{PaneMode, Task, TaskExecutor, method};
use std::sync::Arc;

/// Reads the program of the harness `id`, which the pane of a dispatch needs, off the Core lock,
/// and takes the dispatch from where it is then. A dispatch whose last try failed is answered with
/// that failure, whether or not it tries again now (`retry`).
pub(super) fn read_harness(core: &mut Core, task: &Task, id: &str) -> Result<()> {
    let job = Step::Pane.job(task);
    let (due, last) = core
        .supervisor_retry
        .dispatch_retries
        .last(&job, core.now_ms());
    if due {
        let claimed = task.clone();
        let (directory, id) = (core.directory.clone(), id.to_owned());
        let hooks = Arc::clone(&core.hooks);
        core.spawn_background(
            job,
            move || {
                hooks.before_disk_work(method::TASK_NEXT);
                registry::prepare(&directory, &id)
            },
            move |core, prepared| {
                let (workspace, task_id) = (&claimed.workspace_id, &claimed.task_id);
                let advanced = match Step::Pane.waiting(core, workspace, task_id)? {
                    Some(checkpoint) => prepared.and_then(|harness| {
                        core.advance_task_dispatch(workspace, task_id, checkpoint, Some(harness))
                    }),
                    None => Ok(()),
                };
                match advanced {
                    Ok(()) => retry::succeeded(core, Step::Pane, &claimed),
                    Err(error) => drop(retry::failed(core, Step::Pane, &claimed, error)?),
                }
                Ok(())
            },
        )?;
    }
    last
}

/// The pane that `task` opens, with an agent of `preset` whose harness was read.
pub(super) fn prepare(
    core: &Core,
    task: &Task,
    pane_id: &str,
    cwd: &str,
    preset: &TaskExecutor,
    harness: PreparedHarness,
    ceiling: Option<ModeCeiling>,
) -> Result<(StoredPane, State, Screen)> {
    let (launch, digest) = harness.of(required_harness(preset)?)?;
    // A task is started by an agent or a rule, never by the person who reads the notice.
    crate::agents::adapter_consent::require(&core.store, &launch, None)?;
    let mode = core.new_pane_mode(preset)?;
    let mut state = State::new(launch, digest, mode)?;
    state.mode_ceiling = ceiling;
    for (name, value) in [("model", &preset.model), ("effort", &preset.effort)] {
        if let Some(value) = value {
            state
                .requested_options
                .insert(name.into(), soyeht_protocol::ConfigValue::V0(value.clone()));
        }
    }
    let pane = model::new_pane(
        PaneMode::Agent,
        task.workspace_id.clone(),
        task.title.clone(),
        cwd,
    )
    .with_id(pane_id)
    .starting("Starting task session")
    .recorded_agent(state.public(core.now_ms()), 80, 24);
    let screen = Screen::open(&core.directory.join("sessions").join(pane_id), true)?;
    Ok((model::stored_pane(pane), state, screen))
}
