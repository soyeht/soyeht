//! Moving a live agent session to another computer (contract 26, ADR 0187), the source's side.
//!
//! The engine here knows nothing of the engine the session goes to: a client carries the move
//! and calls each side with the methods of the `move` family. Every step that reads a folder
//! runs git off the Core lock (ADR 0079), through `soyeht_vcs::carry`, which takes every limit
//! and name from the generated `soyeht_protocol` code.
//!
//! The pieces are free functions over the Core, not another `impl Core`:
//! - `check`: `move.check`, the read-only question of the sheet;
//! - `prepare`: `move.prepare`, the fence, the packing and the tick that carries them on;
//! - `artifacts`: what is packed, split into parts and hashed, and read back by `move.part.get`;
//! - `native`: the harness's own session files, which travel when its adapter says where they are;
//! - `commit`: `move.commit`, `move.cancel` and the release that lifts the fence;
//! - `status`: `move.status`, the `moves` section of the snapshot, and the events;
//! - `guard`: the answers of a fenced pane (contract 26, section 8.1).
//!
//! The target's side, which the same engine can play for another move:
//! - `target`: `move.target.check`, and the refusals of section 7.1 that `move.receive` repeats;
//! - `manifest`: what the target believes of a manifest (nothing it cannot check);
//! - `receive` and `put`: `move.receive` and `move.part.put`, which hold the parts;
//! - `materialize`, `arrival` and `start`: the worktree, the pane that is not started and the
//!   start of its agent after the source committed;
//! - `clean`: the worktree a move made, and its removal;
//! - `references`: the end of the references a move made in a repository, on either side;
//! - `stage`: the parts on disk, the end of a target's move and its expiries.

mod arrival;
mod artifacts;
mod check;
mod clean;
mod clone;
mod commit;
mod guard;
mod manifest;
mod materialize;
pub(crate) mod native;
mod prepare;
mod push;
mod put;
mod receive;
mod references;
mod repo_key;
mod stage;
mod start;
mod status;
mod target;

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
};
use serde_json::Value;
use soyeht_protocol::{
    ErrorData, ErrorKind, MoveRefusal, MoveSide, MoveState, RpcError, error_code, limits, method,
    move_rules::SECRET_NAMES,
};
use soyeht_vcs::carry::{Author, Limits, Rules};
use std::{collections::BTreeMap, time::Duration};

pub(crate) use guard::{refuse_busy, refuse_busy_for, refuse_close, refuse_message};
pub(crate) use prepare::lost;
pub(crate) use put::{part_put, prepare as prepare_part};
pub(crate) use status::snapshot;

/// The longest one git command of a move may run.
const GIT_DEADLINE: Duration = Duration::from_secs(60);
/// What one git command of a move may print: the names of every file of a large project.
const GIT_OUTPUT_BYTES: usize = 16 << 20;
/// The longest a fetch from the target's own origin may take; the source never fetches.
const FETCH_DEADLINE: Duration = Duration::from_secs(120);
/// How long a request that reads a move's files may take before it answers.
const READ_DEADLINE: Duration = Duration::from_secs(10);

/// When each move last published its progress, so the clients hear at most one report every
/// `x-clientPolicy.move.progressMs` (contract 26, section 9.3).
#[derive(Default)]
pub(crate) struct Progress {
    last_ms: BTreeMap<String, i64>,
    /// When `stage::expire` last looked for a move that waited too long.
    expiry_ms: i64,
    /// When `clone::sweep` last looked for a clone no move owns; none since the engine started.
    sweep_ms: Option<i64>,
    /// The pace of a commit's give-back the store would not take.
    give_back: commit::Retry,
    /// The looks for references that stayed long enough.
    references: references::Looks,
}

impl Progress {
    /// Whether a report of `move_id` is due at `now_ms`, and if so, that it was made.
    fn due(&mut self, move_id: &str, now_ms: i64) -> bool {
        let wait = soyeht_protocol::client_policy::MOVE_PROGRESS_MS as i64;
        match self.last_ms.get(move_id) {
            Some(last) if now_ms - last < wait => false,
            _ => {
                self.last_ms.insert(move_id.to_owned(), now_ms);
                true
            }
        }
    }

    /// Whether the look for moves that waited too long is due at `now_ms`, `every` seconds after
    /// the last, and if so, that it was made.
    fn expiry_due(&mut self, now_ms: i64, every: i64) -> bool {
        if now_ms.saturating_sub(self.expiry_ms) < every.saturating_mul(1000) {
            return false;
        }
        self.expiry_ms = now_ms;
        true
    }

    /// Whether the sweep of clones is due at `now_ms`: at the first look and then `every`
    /// seconds after the last, and if so, that it was made.
    fn sweep_due(&mut self, now_ms: i64, every: i64) -> bool {
        first_and_every(&mut self.sweep_ms, now_ms, every)
    }

    fn forget(&mut self, move_id: &str) {
        self.last_ms.remove(move_id);
    }
}

/// Whether a periodic look is due at `now_ms`: the first one, and then `every` seconds after the
/// last. If so, `last_ms` says it was made.
fn first_and_every(last_ms: &mut Option<i64>, now_ms: i64, every: i64) -> bool {
    let due = last_ms.is_none_or(|last| now_ms.saturating_sub(last) >= every.saturating_mul(1000));
    if due {
        *last_ms = Some(now_ms);
    }
    due
}

pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        method::MOVE_CHECK
            | method::MOVE_TARGET_CHECK
            | method::MOVE_PREPARE
            | method::MOVE_PART_GET
            | method::MOVE_RECEIVE
            | method::MOVE_MATERIALIZE
            | method::MOVE_START
            | method::MOVE_WORKTREE_CLEAN
            | method::MOVE_PUSH
            | method::MOVE_COMMIT
            | method::MOVE_CANCEL
            | method::MOVE_STATUS
    )
}

/// Whether the engine is at a step of a move: every job and hold of one has a key that begins so.
pub(crate) fn working(core: &Core) -> bool {
    core.background.any_under("move-")
}

/// Whether an open pane says its move is in `state`, which the tick asks before the store.
fn any_pane_is(core: &Core, state: MoveState) -> bool {
    core.panes.values().any(|running| {
        running
            .stored
            .pane
            .r#move
            .as_ref()
            .is_some_and(|held| held.state == state)
    })
}

/// The work of the tick: the packing and the fences of the moves that begin here, the commits no
/// read is under way for, and the end of the moves nobody carries on.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    // First, so that no other step's failure keeps a row `committing`.
    commit::advance(core);
    prepare::advance(core)?;
    native::settle::settle(core)?;
    stage::expire(core)?;
    clone::sweep(core)?;
    references::expire(core)
}

/// Routes a request of the `move` family, but `move.part.put`, which comes with the bytes of its
/// part and is answered by `part_put`.
pub(crate) fn request(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Outcome> {
    match method {
        method::MOVE_CHECK => check::check(core, params),
        method::MOVE_TARGET_CHECK => target::target_check(core, params),
        method::MOVE_RECEIVE => receive::receive(core, connection, params),
        method::MOVE_MATERIALIZE => materialize::materialize(core, connection, params),
        method::MOVE_START => start::start(core, connection, params),
        method::MOVE_WORKTREE_CLEAN => clean::worktree_clean(core, connection, params),
        method::MOVE_PUSH => push::push(core, connection, params),
        method::MOVE_PREPARE => prepare::prepare(core, connection, params),
        method::MOVE_PART_GET => artifacts::part_get(core, params),
        method::MOVE_COMMIT => commit::commit(core, connection, params),
        method::MOVE_CANCEL => cancel(core, connection, params),
        method::MOVE_STATUS => status::status(core, params),
        _ => Err(errors::invalid("Method unavailable")),
    }
}

/// `move.cancel` on whichever side the move is on here: the source lifts its fence, the target
/// takes its staging away.
fn cancel(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: soyeht_protocol::MoveCancelParams = crate::model::typed_params(params)?;
    let held = soyeht_store::moves::get(&core.store, &request.move_id).map_err(errors::storage)?;
    match held {
        Some(row) if row.side == MoveSide::Target => {
            if request.force == Some(true) {
                return Err(errors::invalid(
                    "Only a committed move is released by force",
                ));
            }
            if let Some(result) = core.repeated_mutation(connection, method::MOVE_CANCEL, params)? {
                return Ok(Outcome::Reply(result));
            }
            stage::cancel(core, connection, params, row).map(Outcome::Reply)
        }
        _ => commit::cancel(core, connection, params),
    }
}

/// Asks again for the work a stop of the engine cut short (contract 26, section 8.2): a commit
/// that was reading the folder is `prepared` again, which it was until the read ended.
pub(crate) fn reconcile(core: &mut Core) {
    errors::log_if_failed("engine.move_reconcile_failed", commit::reconcile(core));
    errors::log_if_failed(
        "engine.move_materialize_reconcile_failed",
        materialize::reconcile(core),
    );
}

/// The rules every git call of a move obeys: the generated limits and secret names, and the
/// identity the commits of the work are by (a person may have none configured).
pub(crate) fn rules() -> Rules {
    let limits = Limits {
        file_bytes: limits::MOVE_FILE_BYTES as u64,
        git_bytes: limits::MOVE_GIT_BYTES as u64,
        listed_files: limits::MOVE_LISTED_FILES,
        listed_name_bytes: limits::MOVE_LISTED_NAME_BYTES,
        command: soyeht_process::Limits::new(GIT_DEADLINE, GIT_OUTPUT_BYTES),
        fetch_timeout: FETCH_DEADLINE,
    };
    let author = Author {
        name: "Soyeht".into(),
        email: "move@soyeht.invalid".into(),
    };
    // The module asks the file system whether names fold case, in the folder it works in.
    Rules::new(
        limits,
        author,
        SECRET_NAMES,
        None,
        crate::agents::environment::git_probe,
    )
}

/// A refusal of a step of a move, which a client reads as `move_refused` with the reason and the
/// side that refused. `message` is for a log; the client chooses its own words from the reason.
pub(crate) fn refused(reason: MoveRefusal, message: &str) -> errors::Error {
    refusal(MoveSide::Source, reason, message)
}

/// [`refused`] by the target.
pub(crate) fn refused_by_target(reason: MoveRefusal, message: &str) -> errors::Error {
    refusal(MoveSide::Target, reason, message)
}

fn refusal(side: MoveSide, reason: MoveRefusal, message: &str) -> errors::Error {
    errors::Error::RecordedRpc(RpcError {
        code: error_code(&ErrorKind::MoveRefused),
        message: message.into(),
        data: ErrorData {
            kind: ErrorKind::MoveRefused,
            detail: None,
            retry_after_sec: None,
            move_reason: Some(reason),
            side: Some(side),
        },
    })
}

/// Applies move background jobs until none are running, up to two seconds.
#[cfg(test)]
pub(super) fn wait_for_moves(core: &mut Core) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        core.apply_background();
        if !working(core) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    core.apply_background();
    assert!(!working(core), "move background work did not finish");
}
