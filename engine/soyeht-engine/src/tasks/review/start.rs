//! The start of a contract-drift review: the reviewer's pane and agent, and what is stored and
//! published when it begins.

use super::ReviewCheckpoint;
use crate::{
    agents::{mode_ceiling::ModeCeiling, state::State},
    core::Core,
    errors::{self, Result},
    model::{self, PaneSetup as _, StoredPane},
    panes::persist_new_pane,
    screen::Screen,
    tasks::{drift::reviewer_prompt, events, revision::RevisionSnapshot},
};
use serde_json::Value;
use soyeht_protocol::{PaneMode, PromptOrigin, Task, TaskMove};
use soyeht_store::{
    agents,
    database::Change,
    tasks::{RestartTaskReview, ReviewStage},
};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) struct PreparedReviewer {
    pub(super) saved: StoredPane,
    pub(super) state: State,
    pub(super) screen: Screen,
    prompt: soyeht_protocol::PromptItem,
    checkpoint: ReviewCheckpoint,
}

pub(crate) fn review_repository(core: &Core, task: &Task) -> Result<PathBuf> {
    if let Some(worktree) = &task.worktree {
        return Ok(PathBuf::from(&worktree.path));
    }
    let pane = task
        .owner_pane_id
        .as_deref()
        .and_then(|id| core.panes.get(id))
        .ok_or_else(|| errors::stale_attempt("Task executor pane is unavailable"))?;
    Ok(PathBuf::from(&pane.stored.pane.cwd))
}

pub(super) fn prepare_reviewer(
    core: &Core,
    task: &Task,
    revision: RevisionSnapshot,
) -> Result<PreparedReviewer> {
    let executor_id = task
        .owner_pane_id
        .as_deref()
        .ok_or_else(|| errors::stale_attempt("Task has no executor"))?;
    let executor = core.agent_state(executor_id)?;
    let ceiling = ModeCeiling::of(&executor, true);
    let mut state = State::new(
        executor.launch.clone(),
        executor.binary_digest.clone(),
        reviewer_mode(&executor, &ceiling),
    )?;
    state.mode_ceiling = Some(ceiling);
    copy_review_options(&executor, &mut state);
    state.disable_mcp();
    let repository = review_repository(core, task)?;
    let prompt = state.enqueue(
        reviewer_prompt(task, &revision)?,
        PromptOrigin::Automatic,
        core.timestamp(),
    )?;
    let saved = reviewer_pane(core, task, &state, &repository)?;
    let screen = Screen::open(
        &core.directory.join("sessions").join(&saved.pane.pane_id),
        true,
    )?;
    Ok(PreparedReviewer {
        checkpoint: ReviewCheckpoint {
            executor_pane_id: executor_id.into(),
            prompt_id: prompt.prompt_id.clone(),
            revision,
            completion: None,
            findings: None,
            decision: None,
            reviewer_stopped: None,
        },
        saved,
        state,
        screen,
        prompt,
    })
}

/// A reviewer only reads: it starts in the harness's plan mode, else its first standard mode,
/// never in a mode that approves everything and never in a mode above its executor's, which the
/// `ceiling` holds.
pub(super) fn reviewer_mode(executor: &State, ceiling: &ModeCeiling) -> Option<String> {
    let modes = &executor.options.mode()?.options;
    ["plan", "standard"].iter().find_map(|kind| {
        modes
            .iter()
            .filter(|choice| choice.kind.as_deref() == Some(*kind))
            .find(|choice| {
                ceiling.allows(&executor.launch.id, &choice.value, choice.kind.as_deref())
            })
            .map(|choice| choice.value.clone())
    })
}

fn copy_review_options(executor: &State, reviewer: &mut State) {
    let shared = |id: &str| matches!(id, "model" | "effort");
    for option in executor.options.values.iter().filter(|o| shared(&o.id)) {
        reviewer
            .requested_options
            .insert(option.id.clone(), option.current_value.clone());
    }
}

fn reviewer_pane(core: &Core, task: &Task, state: &State, repository: &Path) -> Result<StoredPane> {
    let executor = task
        .owner_pane_id
        .as_deref()
        .and_then(|id| core.panes.get(id))
        .ok_or_else(|| errors::stale_attempt("Task executor pane is unavailable"))?;
    let cwd = repository
        .to_str()
        .ok_or_else(|| errors::invalid("Review directory must be UTF-8"))?;
    let pane = model::new_pane(
        PaneMode::Agent,
        task.workspace_id.clone(),
        format!("Review {}", task.task_id),
        cwd,
    )
    .starting("Starting contract-drift review")
    .recorded_agent(
        state.public(core.now_ms()),
        executor.stored.pane.cols,
        executor.stored.pane.rows,
    );
    Ok(StoredPane {
        pane,
        closed: false,
        instance_key: Uuid::new_v4().to_string(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    })
}

pub(super) fn persist_review_start(
    change: &Change<'_>,
    current: &Task,
    updated: &Task,
    expected_task: u32,
    movement: &TaskMove,
    prepared: &PreparedReviewer,
    prior_version: Option<u32>,
) -> soyeht_store::Result<Option<(String, Value)>> {
    change.replace_task(updated, expected_task)?;
    let attention_event = if current.blocking.is_some() {
        change.clear_task_retry(&current.workspace_id, &current.task_id)?;
        crate::tasks::blocking::clear_blocking_attention(
            change,
            &current.workspace_id,
            &current.task_id,
        )?
    } else {
        None
    };
    change.insert_move(&current.workspace_id, &current.task_id, movement)?;
    persist_new_pane(change, &prepared.saved, Some(&prepared.state))?;
    agents::enqueue_prompt(change, &prepared.saved.pane.pane_id, &prepared.prompt)?;
    if let Some(version) = prior_version {
        change.restart_task_review(RestartTaskReview {
            workspace_id: &current.workspace_id,
            task_id: &current.task_id,
            attempt: current.current_attempt,
            expected_version: version,
            reviewer_pane_id: &prepared.saved.pane.pane_id,
            stage: ReviewStage::PromptAccepted,
            payload: &prepared.checkpoint,
        })?;
    } else {
        change.insert_task_review(
            &current.workspace_id,
            &current.task_id,
            current.current_attempt,
            &prepared.saved.pane.pane_id,
            &prepared.checkpoint,
        )?;
        change.replace_task_review(
            &current.workspace_id,
            &current.task_id,
            current.current_attempt,
            1,
            ReviewStage::PromptAccepted,
            &prepared.checkpoint,
        )?;
    }
    Ok(attention_event)
}

pub(super) fn review_start_events(
    task: &Task,
    movement: &TaskMove,
    reviewer: &StoredPane,
) -> Result<Vec<(String, Value)>> {
    Ok(vec![
        events::moved(task, movement),
        events::updated(task),
        events::phrase_changed(task),
        model::pane_created(&reviewer.pane)?,
    ])
}
