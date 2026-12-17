//! The worktree a move made, and its removal (contract 26, sections 8.2 and 9.2).
//!
//! `move.worktree.clean` and the cancel of an arrival remove it through `WorktreePort::clean`,
//! which refuses a worktree with changes or one a process uses, and the move keeps it then and
//! says so. The port runs off the Core lock (ADR 0079).

use super::{stage, status};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::{Offload, SharedPort},
    tasks::worktree::{CleanOutcome, WorktreePort},
};
use serde_json::Value;
use soyeht_protocol::{MoveSide, MoveWorktreeCleanParams, MoveWorktreeCleanResult, method};
use soyeht_store::moves::{self, MoveRow};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// A list, a process scan and a removal, plus a wait behind other users of `wt`.
const CLEAN_TIMEOUT: Duration = Duration::from_secs(300);

/// What removing a move's worktree needs, copied under the lock.
pub(super) struct Worktree {
    repository: PathBuf,
    /// The worktree itself, as the worktree program names it.
    root: PathBuf,
    branch: String,
}

/// The worktree of a move that has made one: its repository (the workspace's folder), the folder
/// its pane works in (the worktree, or a folder inside it) and its branch.
pub(super) fn of(core: &Core, row: &MoveRow) -> Result<Option<Worktree>> {
    let (Some(pane), Some(workspace), Some(branch)) = (
        row.pane_id.as_deref(),
        row.workspace_id.as_deref(),
        row.branch.clone(),
    ) else {
        return Ok(None);
    };
    let Some(running) = core.panes.get(pane) else {
        return Ok(None);
    };
    // The pane works in the worktree or in the subfolder of it the move named.
    let mut root = PathBuf::from(&running.stored.pane.cwd);
    let depth = row
        .manifest
        .as_ref()
        .and_then(|manifest| manifest.subfolder.as_deref())
        .map_or(0, |subfolder| Path::new(subfolder).components().count());
    for _ in 0..depth {
        root.pop();
    }
    Ok(Some(Worktree {
        repository: PathBuf::from(model::workspace(&core.store, workspace)?.path),
        root,
        branch,
    }))
}

/// Removes the worktree, off the lock.
pub(super) fn remove(
    worktrees: &SharedPort<dyn WorktreePort>,
    worktree: &Worktree,
) -> Result<CleanOutcome> {
    worktrees.with(|port| port.clean(&worktree.repository, &worktree.root, &worktree.branch))
}

/// `move.worktree.clean`.
pub(super) fn worktree_clean(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveWorktreeCleanParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_WORKTREE_CLEAN, params)? {
        return Ok(Outcome::Reply(result));
    }
    let row = moves::get(&core.store, &request.move_id)
        .map_err(errors::storage)?
        .filter(|row| row.side == MoveSide::Target)
        .ok_or_else(|| errors::not_found("Move not found"))?;
    let Some(worktree) = of(core, &row)? else {
        return answer(
            core,
            connection,
            params,
            CleanOutcome {
                cleaned: false,
                reason: Some("The move has no worktree".into()),
            },
        )
        .map(Outcome::Reply);
    };
    let worktrees = core.worktrees.clone();
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Worktree cleanup timed out",
        CLEAN_TIMEOUT,
        move || remove(&worktrees, &worktree),
        move |core, outcome| answer(core, &connection, &params, outcome?).map(Outcome::Reply),
    )))
}

fn answer(
    core: &mut Core,
    connection: &str,
    params: &Value,
    outcome: CleanOutcome,
) -> Result<Value> {
    let result = model::to_value(&MoveWorktreeCleanResult {
        cleaned: outcome.cleaned,
        reason: outcome.reason,
    })?;
    let stored = result.clone();
    core.mutate(connection, method::MOVE_WORKTREE_CLEAN, params, move |_| {
        Ok((stored, Vec::new()))
    })?;
    Ok(result)
}

/// After a cancel: removes the worktree in the background. One that holds changes is kept, and
/// the move says so with the reason `worktree_kept`, which the person reads.
pub(super) fn after_cancel(core: &mut Core, row: &MoveRow, worktree: Worktree) -> Result<()> {
    let worktrees = core.worktrees.clone();
    let id = row.move_id.clone();
    core.spawn_background(
        format!("move-worktree:{id}"),
        move || remove(&worktrees, &worktree),
        move |core, outcome| keep_or_forget(core, &id, outcome),
    )
}

fn keep_or_forget(core: &mut Core, move_id: &str, outcome: Result<CleanOutcome>) -> Result<()> {
    let kept = match outcome {
        Ok(outcome) => !outcome.cleaned,
        Err(error) => {
            soyeht_platform::log::failure("engine.move_worktree_clean_failed", &error);
            true
        }
    };
    let Some(mut row) = moves::get(&core.store, move_id).map_err(errors::storage)? else {
        return Ok(());
    };
    if !kept {
        return Ok(());
    }
    row.reason = Some("worktree_kept".into());
    row.updated_unix = core.now_unix();
    let event = status::updated(&row, false)?;
    stage::save_engine_row(core, &row, vec![event])
}
