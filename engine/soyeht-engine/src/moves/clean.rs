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
use soyeht_protocol::{MoveWorktreeCleanParams, MoveWorktreeCleanResult, method};
use soyeht_store::moves::{self, MoveRow};
use std::{path::PathBuf, time::Duration};

/// A list, a process scan and a removal, plus a wait behind other users of `wt`.
const CLEAN_TIMEOUT: Duration = Duration::from_secs(300);

/// What removing a move's worktree needs, copied under the lock.
pub(super) struct Worktree {
    repository: PathBuf,
    /// The worktree itself, as the worktree program names it.
    root: PathBuf,
    branch: String,
}

/// The worktree of a move that has made one, from what the move recorded when it made it: the
/// repository it belongs to, the worktree and the branch. It does not depend on the pane or the
/// workspace, which the person may have closed since: the move can always be cancelled, and the
/// worktree it made always cleaned.
pub(super) fn of(row: &MoveRow) -> Option<Worktree> {
    Some(Worktree {
        repository: PathBuf::from(row.repository.as_deref()?),
        root: PathBuf::from(row.worktree.as_deref()?),
        branch: row.branch.clone()?,
    })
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
    let row = match stage::open_target(
        core,
        connection,
        method::MOVE_WORKTREE_CLEAN,
        params,
        &request.move_id,
    )? {
        stage::Opened::Row(row) => row,
        stage::Opened::Repeated(result) => return Ok(Outcome::Reply(result)),
    };
    let Some(worktree) = of(&row) else {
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
    stage::save_engine_row(core, &row, serde_json::json!({}), vec![event])
}
