//! `move.start`: the target starts the agent of an arrival, after the source committed (contract
//! 26, sections 6.1, 6.2 and 8.1).
//!
//! The engine of the target does not know the source, so it cannot check the order: the carrier
//! is bound by it, and the `commitSeq` it brings is kept in the row. A start without one is
//! refused. The conversation continues from the harness's own session when the source sent its
//! files and this machine can place them (`native`), and from the package otherwise; the files
//! are placed off the Core lock, and the answer waits for that.

use super::{
    native::{self, arrival::Plan},
    refused_by_target, stage, status, target,
};
use crate::offload::Offload;
use crate::{
    agents::{handover, state::MovedSession},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
};
use serde_json::Value;
use soyeht_protocol::{
    MoveContinuation, MoveManifest, MoveStartParams, MoveState, MoveStateResult, PaneArrival,
    PaneState, method,
};
use soyeht_store::moves::MoveRow;
use std::time::Duration;

/// Reading and writing up to `moveNativeBytes` of a session's files.
const PLACE_DEADLINE: Duration = Duration::from_secs(30);

/// What the placing of the session found.
type Placed = std::result::Result<native::arrival::Placed, &'static str>;

fn start_key(move_id: &str) -> String {
    format!("move-start:{move_id}")
}

/// `move.start`.
pub(super) fn start(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveStartParams = model::typed_params(params)?;
    let (row, manifest, pane) = match open(core, connection, params, &request)? {
        Opened::Repeated(result) => return Ok(Outcome::Reply(result)),
        Opened::Ready(ready) => *ready,
    };
    let cwd = core.pane(&pane)?.stored.pane.cwd.clone();
    let job = match native::arrival::plan(core, &row.move_id, &manifest, &cwd) {
        Plan::Place(job) => job,
        Plan::Package(reason) => {
            return finish(
                core,
                (connection, params),
                (row, &manifest.branch, pane),
                Some(&Err(reason)),
            );
        }
    };
    // Two starts of one move would write the same folder: the second waits for the first.
    let key = start_key(&row.move_id);
    if core.background.is_held(&key) {
        return Err(errors::pane_busy(
            "The session of this move is being placed",
        ));
    }
    // Held for twice the deadline at most: a connection that ends drops the request without its
    // last step, which would never let the move be started again.
    core.background.hold(&key, PLACE_DEADLINE * 2);
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Placing the session of a move timed out",
        PLACE_DEADLINE,
        move || job.run(),
        move |core, placed| {
            core.background.release(&key);
            let placed: Placed = placed.unwrap_or_else(|error| {
                soyeht_platform::log::failure("engine.move_native_failed", &error);
                Err(native::reason::REFUSED)
            });
            let outcome = placed_start(core, (&connection, &params), &placed);
            discard(core, &key, placed);
            outcome
        },
    )))
}

/// Starts the agent with the placed session, if the move can still be started: it may have ended
/// while the files were written, and is read again.
fn placed_start(
    core: &mut Core,
    (connection, params): (&str, &Value),
    placed: &Placed,
) -> Result<Outcome> {
    let request: MoveStartParams = model::typed_params(params)?;
    match open(core, connection, params, &request)? {
        Opened::Ready(ready) => {
            let (row, manifest, pane) = *ready;
            finish(
                core,
                (connection, params),
                (row, &manifest.branch, pane),
                Some(placed),
            )
        }
        Opened::Repeated(result) => Ok(Outcome::Reply(result)),
    }
}

/// Lets go of a placed session. One that no agent was started for takes its folder away, which
/// walks it: that is a background job, never done under the lock. The `Placed` itself is let go
/// of with nothing left to remove, so dropping it does no IO here.
fn discard(core: &mut Core, key: &str, placed: Placed) {
    let Ok(placed) = placed else { return };
    let Some(folder) = placed.release() else {
        return;
    };
    let started = core.spawn_background(
        // A key of its own: a job that is running or cooling down would decline this one.
        format!("{key}:remove:{}", uuid::Uuid::new_v4()),
        move || {
            native::remove(&folder);
            Ok(())
        },
        |_, removed| removed,
    );
    if let Err(error) = started {
        // The folder stays, owner-only and named by the move: the log says the job did not start.
        soyeht_platform::log::failure("engine.move_native_remove_not_started", &error);
    }
}

/// A move that can be started, with its manifest and its pane.
type Ready = (MoveRow, MoveManifest, String);

enum Opened {
    Repeated(Value),
    Ready(Box<Ready>),
}

/// Reads the move of a request that starts it, and refuses what cannot be started: the answer of
/// a start that was answered before, an arrival that is not ready, a start with no `commitSeq`,
/// a pane that was closed, a harness that cannot run here.
fn open(
    core: &mut Core,
    connection: &str,
    params: &Value,
    request: &MoveStartParams,
) -> Result<Opened> {
    let row = match stage::open_target(
        core,
        connection,
        method::MOVE_START,
        params,
        &request.move_id,
    )? {
        stage::Opened::Row(row) => *row,
        stage::Opened::Repeated(result) => return Ok(Opened::Repeated(result)),
    };
    match row.state {
        MoveState::Arrived => {}
        MoveState::Started => {
            return Ok(Opened::Repeated(model::to_value(&MoveStateResult {
                state: MoveState::Started,
            })?));
        }
        MoveState::Materializing | MoveState::Receiving | MoveState::Received => {
            return Err(errors::pane_busy("The arrival is not ready"));
        }
        _ => return Err(errors::not_found("Move not found")),
    }
    request
        .commit_seq
        .parse::<u64>()
        .ok()
        .filter(|seq| *seq > 0)
        .ok_or_else(|| errors::invalid("A start needs the commitSeq of the source"))?;
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest")?;
    let pane = row
        .pane_id
        .clone()
        .filter(|pane| core.panes.get(pane).is_some_and(|open| !open.stored.closed));
    let Some(pane) = pane else {
        stage::cancel_row(core, row, "pane_closed", None)?;
        return Err(errors::not_found("The arrival was closed"));
    };
    if let Some(reason) = target::harness_refusal(core, &manifest.pane.harness) {
        return Err(refused_by_target(reason, "The harness cannot run here"));
    }
    Ok(Opened::Ready(Box::new((row, manifest, pane))))
}

/// Starts the agent of the arrival. `placed` is what became of the harness's own session, which
/// the agent keeps once it is started.
fn finish(
    core: &mut Core,
    (connection, params): (&str, &Value),
    (mut row, manifest_branch, pane): (MoveRow, &str, String),
    placed: Option<&Placed>,
) -> Result<Outcome> {
    let request: MoveStartParams = model::typed_params(params)?;
    let seq = request.commit_seq.parse::<u64>().unwrap_or(0);
    let mut saved = core.pane(&pane)?.stored.clone();
    let mut state = core.agent_state(&pane)?;
    let branch = row
        .branch
        .clone()
        .unwrap_or_else(|| manifest_branch.to_owned());
    let native = matches!(placed, Some(Ok(_)));
    handover::queue_move_start(
        &core.store,
        &saved,
        &mut state,
        (&row.peer.name, &branch),
        (request.r#continue, native),
        &core.timestamp(),
    )?;
    row.state = MoveState::Started;
    row.commit_seq = Some(seq);
    row.reason = match placed {
        Some(Err(reason)) => Some((*reason).to_owned()),
        _ => None,
    };
    if let Some(Ok(placed)) = placed {
        // The harness loads the session by this id, as it does after any restart.
        state.session_id = Some(placed.session.clone());
        state.moved_session = Some(MovedSession {
            move_id: row.move_id.clone(),
            session_id: placed.session.clone(),
        });
    }
    row.updated_unix = core.now_unix();
    // The pane is an ordinary one from here: a restart starts it as it starts any other. What the
    // arrival said of itself stays on it, so a window that was not there, or that opens again,
    // draws the same card (section 10.2).
    saved.pane.arrival = Some(PaneArrival {
        move_id: row.move_id.clone(),
        peer: row.peer.clone(),
        at: saved.pane.r#move.as_ref().and_then(|held| held.at.clone()),
        continuation: if native {
            MoveContinuation::Native
        } else {
            MoveContinuation::Package
        },
        warnings: saved
            .pane
            .r#move
            .as_ref()
            .and_then(|held| held.warnings.clone()),
    });
    saved.pane.r#move = None;
    saved.pane.state = PaneState::Starting;
    saved.pane.phrase = "Starting agent".into();
    let result = model::to_value(&MoveStateResult {
        state: MoveState::Starting,
    })?;
    let changes = status::row_changes(&row, status::updated(&row, false)?);
    core.commit_agent(
        saved,
        state,
        changes,
        Some((connection, method::MOVE_START, params)),
        result.clone(),
    )?;
    if let Some(Ok(placed)) = placed {
        // The agent that loads the session is started: the folder is the harness's now.
        placed.keep();
    }
    status::forget(core, &row.move_id);
    errors::log_if_failed(
        "engine.move_clean_failed",
        super::commit::clean(core, &row.move_id, "started"),
    );
    core.spawn_then_reply(&pane, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offload::Background,
        test_panes::{Answering, core_with_agent, handshaken_connection},
    };
    use serde_json::json;
    use soyeht_protocol::MoveSide;
    use soyeht_ptyd::wire::Response;

    #[test]
    fn a_clean_failure_in_move_start_still_starts_the_pane() {
        let (mut core, directory) = core_with_agent(&[]);
        core.link_supervisor(Box::new(Answering(|_| Ok(Response::Ok))));
        let peer = json!({"engineId": "other", "name": "Studio"});
        let peer = serde_json::from_value(peer).unwrap();
        let row = MoveRow {
            side: MoveSide::Target,
            state: MoveState::Arrived,
            branch: Some("main".into()),
            ..super::super::prepare::row_of_a_test(&core, "move", "agent", peer).unwrap()
        };
        super::super::prepare::write(&mut core, &row, false, None, json!({})).unwrap();
        let (connection, _receiver) = handshaken_connection(&mut core);
        core.background = Background::unstartable();
        let params = json!({
            "moveId": "move",
            "commitSeq": "1",
            "continue": false,
            "idempotencyKey": "start"
        });
        let key = core.panes["agent"].stored.instance_key.clone();
        let job = crate::process_start::pane_start_job("agent", &key);
        assert!(core.background.accepts(&job));
        let reply = finish(
            &mut core,
            (&connection, &params),
            (row, "main", "agent".into()),
            None,
        );
        assert!(matches!(reply, Ok(Outcome::Reply(value)) if value["state"] == "starting"));
        assert!(!core.background.accepts(&job));
        crate::test_paths::remove_after(core, directory);
    }
}
