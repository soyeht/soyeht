//! What the pane of a dispatch needs before it starts.

use super::required_harness;
use crate::{
    agents::{
        mode_ceiling::ModeCeiling,
        registry::{self, PreparedHarness},
        state::State,
    },
    core::Core,
    errors::{self, Result},
    model::{self, PaneSetup as _, StoredPane},
    screen::Screen,
};
use soyeht_protocol::{PaneMode, Task, TaskExecutor, method};
use std::sync::Arc;
use uuid::Uuid;

/// Reads the program of the harness `id`, which the pane of a dispatch needs, off the Core lock,
/// and takes the dispatch from where it is then.
pub(super) fn read_harness(core: &mut Core, task: &Task, id: &str) -> Result<()> {
    let (workspace, task_id) = (task.workspace_id.clone(), task.task_id.clone());
    let (directory, id) = (core.directory.clone(), id.to_owned());
    let hooks = Arc::clone(&core.hooks);
    core.spawn_background(
        format!("task_harness:{workspace}:{task_id}"),
        move || {
            hooks.before_disk_work(method::TASK_NEXT);
            registry::prepare(&directory, &id)
        },
        move |core, prepared| {
            let checkpoint = core
                .store
                .dispatch_checkpoint(&workspace, &task_id)
                .map_err(errors::storage)?;
            match checkpoint.filter(|checkpoint| checkpoint.stage == "worktree_created") {
                Some(checkpoint) => {
                    core.advance_task_dispatch(&workspace, &task_id, checkpoint, Some(prepared?))
                }
                None => Ok(()),
            }
        },
    )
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
    let saved = StoredPane {
        pane,
        closed: false,
        instance_key: Uuid::new_v4().to_string(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    };
    let screen = Screen::open(&core.directory.join("sessions").join(pane_id), true)?;
    Ok((saved, state, screen))
}
