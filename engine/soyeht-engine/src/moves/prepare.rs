//! `move.prepare`: the fence, then the packing (contract 26, sections 5.1, 8.1 and 9.2).
//!
//! The order is fixed. The pane's row and `Pane.move` are written in the commit that stops the
//! agent (or, when a turn is running and the person chose to stop it, in the commit that cancels
//! the turn, the fence following when the turn has ended), so the fence is durable before one
//! byte of the folder is read. The packing then runs off the Core lock and ends in `prepared`
//! with the manifest, or in `released` with the reason.

use super::{
    artifacts,
    check::{self, Known},
    commit, native, refused, rules,
    status::{self, pane_move},
};
use crate::{
    agents::{failures::Fence, state::Phase},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model, text_reduction,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    MoveArtifactKind, MoveManifest, MovePaneSpec, MovePeer, MovePhase, MovePrepareParams,
    MovePrepareResult, MoveRefusal, MoveSide, MoveState, PaneState,
    client_policy::MOVE_ANOTHER_COMPUTER, limits, method,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::{self, CaptureRequest};
use std::path::{Path, PathBuf};

/// What the packing job made.
enum Packed {
    Ready(Box<MoveManifest>),
    /// The folder cannot be carried, or the artifacts are over a limit: the move is released
    /// with this reason.
    Refused(String),
}

/// What the packing needs, copied under the lock.
struct Job {
    data: PathBuf,
    folder: PathBuf,
    move_id: String,
    transcript: Vec<u8>,
    pane: MovePaneSpec,
    harness_version: String,
    harness_fingerprint: String,
    /// Where the harness keeps the session, and the session's id, when its adapter declares it.
    native: Option<(native::Layout, String)>,
    source_name: String,
    at: String,
    /// What a test asks the packing to wait before it reads the folder.
    delay: std::time::Duration,
}

fn pack_key(move_id: &str) -> String {
    format!("move-pack:{move_id}")
}

pub(super) fn prepare(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MovePrepareParams = model::typed_params(params)?;
    if let Some(result) = core.repeated_mutation(connection, method::MOVE_PREPARE, params)? {
        return Ok(Outcome::Reply(result));
    }
    if !carry::is_move_id(&request.move_id) {
        return Err(errors::invalid("A move id holds letters, digits, - and _"));
    }
    if let Some(held) = moves::get(&core.store, &request.move_id).map_err(errors::storage)? {
        // A move id is bound to its pane: another request for it is the same move or a conflict.
        if held.side != MoveSide::Source
            || held.pane_id.as_deref() != Some(request.pane_id.as_str())
        {
            return Err(errors::idempotency_conflict(
                "The move id belongs to another move",
            ));
        }
        return reply(&request.move_id, held.state);
    }
    let pane_id = request.pane_id.as_str();
    let stop_turn = request.stop_turn.unwrap_or(false);
    let facts = match check::facts(core, pane_id)? {
        Known::Settled(reason) => return Err(refused(reason, "This pane cannot move")),
        Known::Facts(facts) => *facts,
    };
    // A turn that is running is stopped when the person said so, and refused when not.
    if let Some(finding) = facts
        .refusals
        .iter()
        .find(|finding| !(stop_turn && finding.reason == MoveRefusal::TurnRunning))
    {
        return Err(refused(finding.reason.clone(), "This pane cannot move"));
    }
    let active = moves::open(&core.store)
        .map_err(errors::storage)?
        .iter()
        .filter(|row| row.state != MoveState::Committed)
        .count();
    if active >= limits::MOVE_ACTIVE {
        return Err(refused(
            MoveRefusal::TooManyMoves,
            "Too many moves are open",
        ));
    }
    let peer = MovePeer {
        engine_id: request.peer.engine_id.clone(),
        name: text_reduction::name(&request.peer.name),
    };
    let row = source_row(core, &request.move_id, pane_id, peer)?;
    let result = model::to_value(&MovePrepareResult {
        move_id: row.move_id.clone(),
        state: MoveState::Preparing,
    })?;
    let user = Some((connection, method::MOVE_PREPARE, params));
    if facts.turn_running {
        stop_the_turn(core, row, user, result.clone())?;
    } else {
        let fence = fence_of(
            &row,
            vec![status::updated(&row, false)?],
            user,
            result.clone(),
        )?;
        core.fence_agent(pane_id, fence)?;
        start_packing(core, &row)?;
    }
    Ok(Outcome::Reply(result))
}

/// The row of a move of the pane `pane` to `peer` that begins now.
fn source_row(core: &Core, move_id: &str, pane: &str, peer: MovePeer) -> Result<MoveRow> {
    let now = core.now_unix();
    let held = &core.pane(pane)?.stored.pane;
    Ok(MoveRow {
        move_id: move_id.to_owned(),
        side: MoveSide::Source,
        state: MoveState::Preparing,
        pane_id: Some(pane.to_owned()),
        workspace_id: Some(held.workspace_id.clone()),
        peer,
        reason: None,
        branch: None,
        repository: Some(held.cwd.clone()),
        worktree: None,
        head: None,
        manifest: None,
        commit_seq: None,
        committed_unix: None,
        created_unix: now,
        updated_unix: now,
    })
}

/// [`source_row`] for the tests of the other steps of a move.
#[cfg(test)]
pub(super) fn row_of_a_test(
    core: &Core,
    move_id: &str,
    pane: &str,
    peer: MovePeer,
) -> Result<MoveRow> {
    source_row(core, move_id, pane, peer)
}

fn reply(move_id: &str, state: MoveState) -> Result<Outcome> {
    Ok(Outcome::Reply(model::to_value(&MovePrepareResult {
        move_id: move_id.to_owned(),
        state,
    })?))
}

fn fence_of<'a>(
    row: &MoveRow,
    events: Vec<(String, Value)>,
    user: Option<(&'a str, &'a str, &'a Value)>,
    result: Value,
) -> Result<Fence<'a>> {
    Ok(Fence {
        reason: format!("Moving to {}", row.peer.name),
        row: row.clone(),
        moving: pane_move(row),
        events,
        user,
        result,
    })
}

/// Records the move and asks the running turn to end. The fence follows on a later tick, when
/// the turn is over (`advance`): a turn that never confirms is failed by the agent's own
/// deadline, which also leaves the agent stopped.
fn stop_the_turn(
    core: &mut Core,
    row: MoveRow,
    user: Option<(&str, &str, &Value)>,
    result: Value,
) -> Result<()> {
    let pane = errors::required(row.pane_id.clone(), "The move has no pane")?;
    let mut state = core.agent_state(&pane)?;
    let mut saved = core.pane(&pane)?.stored.clone();
    saved.pane.r#move = Some(pane_move(&row));
    let mut changes = status::row_changes(&row, status::updated(&row, false)?);
    let (now_ms, timestamp) = (core.now_ms(), core.timestamp());
    crate::agents::methods::cancel(
        &core.store,
        &pane,
        &mut state,
        &mut saved,
        &mut changes,
        now_ms,
        &timestamp,
    )?;
    core.commit_agent(saved, state, changes, user, result)?;
    status::progress(core, &row.move_id, MovePhase::Stopping, 0, 0, true);
    Ok(())
}

/// Carries the moves that are `preparing` on: the fence of a pane whose turn has ended, and the
/// packing, which also starts again after a restart (contract 26, section 8.2).
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    // The pane carries its move, so a tick with no move preparing asks the store nothing.
    if !super::any_pane_is(core, MoveState::Preparing) {
        return Ok(());
    }
    let rows = moves::open(&core.store).map_err(errors::storage)?;
    for row in rows
        .into_iter()
        .filter(|row| row.side == MoveSide::Source && row.state == MoveState::Preparing)
    {
        let Some(pane) = row.pane_id.clone() else {
            continue;
        };
        let Some(agent) = core.agents.get(&pane) else {
            continue;
        };
        if agent.state.phase != Phase::Faulted {
            if agent.state.active.is_some() {
                continue;
            }
            // A helper that started while the turn was ending would be lost with the agent.
            if crate::agents::subagents::any_running(&agent.state) {
                commit::release(core, row, "has_helpers", None, json!({}))?;
                continue;
            }
            let fence = fence_of(&row, Vec::new(), None, json!({}))?;
            core.fence_agent(&pane, fence)?;
        }
        start_packing(core, &row)?;
    }
    Ok(())
}

/// The supervisor lost the process of an agent whose turn a move was waiting to end: nothing is
/// left to wait for, so the agent is fenced now and the packing follows on the next tick.
pub(crate) fn lost(core: &mut Core, pane: &str) -> Result<()> {
    let Some(held) = core.pane(pane)?.stored.pane.r#move.clone() else {
        return Ok(());
    };
    if held.state != MoveState::Preparing {
        return Ok(());
    }
    let Some(row) = moves::get(&core.store, &held.move_id).map_err(errors::storage)? else {
        return Ok(());
    };
    let fence = fence_of(&row, Vec::new(), None, json!({}))?;
    core.fence_agent(pane, fence)
}

/// Starts the packing of a fenced pane, unless it is running. The transcript is read here, under
/// the lock, because the store is the Core's: it is bounded by `moveTranscriptBytes`.
fn start_packing(core: &mut Core, row: &MoveRow) -> Result<()> {
    let key = pack_key(&row.move_id);
    if !core.background.accepts(&key) {
        return Ok(());
    }
    let pane_id = errors::required(row.pane_id.clone(), "The move has no pane")?;
    let pane = core.pane(&pane_id)?.stored.pane.clone();
    let state = core.agent_state(&pane_id)?;
    let public = state.public(core.now_ms());
    let job = Job {
        data: core.directory.clone(),
        folder: PathBuf::from(&pane.cwd),
        move_id: row.move_id.clone(),
        transcript: artifacts::transcript(&core.store, &pane_id, &state)?,
        pane: MovePaneSpec {
            name: pane.name.clone(),
            harness: state.launch.id.clone(),
            model: state.options.current_model().map(str::to_owned),
            effort: check::effort_of(&state),
            mode: state
                .options
                .current_mode()
                .map(str::to_owned)
                .or_else(|| state.mode.clone()),
        },
        harness_version: public.version,
        harness_fingerprint: public.fingerprint,
        native: native::source_of(&core.hooks, &state.launch.id, state.session_id.as_deref()),
        // Read on the target, where "this computer" would be the target itself.
        source_name: text_reduction::name(
            &soyeht_platform::hostname::get().unwrap_or_else(|| MOVE_ANOTHER_COMPUTER.into()),
        ),
        at: core.timestamp(),
        delay: core.hooks.move_pack_delay(),
    };
    let id = row.move_id.clone();
    status::progress(core, &id, MovePhase::Packing, 0, 0, true);
    core.spawn_background(
        key,
        move || pack(job),
        move |core, packed| finish_packing(core, &id, packed),
    )
}

/// Reads the folder into the artifacts and describes them. Everything here is off the lock.
fn pack(job: Job) -> Result<Packed> {
    std::thread::sleep(job.delay);
    let folder = artifacts::fresh_directory(&job.data, &job.move_id)?;
    let outcome = pack_into(&folder, job);
    if !matches!(outcome, Ok(Packed::Ready(_))) {
        artifacts::remove(&folder);
    }
    outcome
}

fn pack_into(folder: &Path, job: Job) -> Result<Packed> {
    let bundle = folder.join(artifacts::GIT_FILE);
    let request = CaptureRequest {
        folder: &job.folder,
        move_id: &job.move_id,
        bundle: &bundle,
    };
    let captured = match carry::capture(&request, &rules()) {
        Ok(captured) => captured,
        Err(error) => {
            let finding = check::refusal_of(error)?;
            return Ok(Packed::Refused(errors::wire_name(&finding.reason)));
        }
    };
    soyeht_platform::fs::write_atomic(
        &folder.join(artifacts::TRANSCRIPT_FILE),
        &job.transcript,
        soyeht_platform::fs::WriteMode::OwnerOnly,
    )
    .map_err(errors::io)?;
    let mut described = Vec::new();
    if captured.bundle_bytes.is_some() {
        described.push(artifacts::describe(folder, MoveArtifactKind::Git)?);
    }
    described.push(artifacts::describe(folder, MoveArtifactKind::Transcript)?);
    if let Some((layout, session)) = &job.native {
        match native::pack(layout, session, &folder.join(artifacts::NATIVE_FILE)) {
            Ok(()) => described.push(artifacts::describe(folder, MoveArtifactKind::Native)?),
            // The move goes on from the package, and the log says why, by kind.
            Err(left) => {
                soyeht_platform::log::event("engine.move_native_left_out", &[("kind", left.kind())])
            }
        }
    }
    let total: u64 = described.iter().fold(0u64, |sum, artifact| {
        sum.saturating_add(artifact.bytes.parse::<u64>().unwrap_or(u64::MAX))
    });
    if total > limits::MOVE_BYTES as u64 {
        return Ok(Packed::Refused(errors::wire_name(&MoveRefusal::TooLarge)));
    }
    Ok(Packed::Ready(Box::new(MoveManifest {
        move_id: job.move_id,
        repo_key: super::repo_key::of(&captured.origin),
        origin: super::repo_key::without_credentials(&captured.origin),
        branch: captured.branch,
        head: captured.head,
        subfolder: check::subfolder(&captured.subfolder),
        artifacts: described,
        pane: job.pane,
        harness_version: Some(job.harness_version),
        harness_fingerprint: Some(job.harness_fingerprint),
        left_behind: check::left_behind(&captured.left_behind),
        source_name: job.source_name,
        at: job.at,
    })))
}

/// Applies what the packing made, under the lock: `prepared` with the manifest, or `released`.
fn finish_packing(core: &mut Core, move_id: &str, packed: Result<Packed>) -> Result<()> {
    let Some(mut row) = moves::get(&core.store, move_id).map_err(errors::storage)? else {
        return Ok(());
    };
    if row.state != MoveState::Preparing {
        // Cancelled while it was packing: the release already took the artifacts away, and what
        // the job wrote after that goes too, off the lock.
        return commit::clean(core, move_id, "late");
    }
    match packed {
        Ok(Packed::Ready(manifest)) => {
            let total = manifest
                .artifacts
                .iter()
                .map(|artifact| artifact.bytes.parse::<u64>().unwrap_or(0))
                .sum::<u64>();
            row.state = MoveState::Prepared;
            row.branch = Some(manifest.branch.clone());
            row.head = Some(manifest.head.clone());
            row.manifest = Some(*manifest);
            row.updated_unix = core.now_unix();
            write(core, &row, true, None, json!({}))?;
            let total = u32::try_from(total).unwrap_or(u32::MAX);
            status::progress(core, move_id, MovePhase::Packing, total, total, true);
            Ok(())
        }
        Ok(Packed::Refused(reason)) => commit::release(core, row, &reason, None, json!({})),
        Err(error) => {
            soyeht_platform::log::failure("engine.move_pack_failed", &error);
            commit::release(core, row, "failed", None, json!({}))
        }
    }
}

/// Writes the row of a move and what the pane says of it, as one commit, and tells the clients.
/// A pane that was closed in the meantime (a record) keeps only the row.
///
/// The commit that releases the source also says that the agent the fence stopped is to be started
/// again. A pane that had no process when it was fenced goes from the fence straight to a start,
/// and one still `Faulted` then is one nothing starts: not the retry of a start that fails, not the
/// reconciliation of a link that was down, not an engine that ended after this commit.
pub(super) fn write(
    core: &mut Core,
    row: &MoveRow,
    with_manifest: bool,
    user: Option<(&str, &str, &Value)>,
    result: Value,
) -> Result<()> {
    let event = status::updated(row, with_manifest)?;
    let open_pane = row.pane_id.as_deref().filter(|pane| {
        core.panes
            .get(*pane)
            .is_some_and(|running| !running.stored.closed)
    });
    let Some(pane) = open_pane.map(str::to_owned) else {
        return super::stage::save_engine_row(core, row, result, vec![event]);
    };
    let mut state = core.agent_state(&pane)?;
    let mut saved = core.pane(&pane)?.stored.clone();
    saved.pane.r#move = (!row.is_final()).then(|| pane_move(row));
    if row.state == MoveState::Released && state.phase == Phase::Faulted {
        state.phase = Phase::Recovering;
        saved.pane.state = PaneState::Recovering;
        saved.pane.phrase = "Starting the agent again".into();
    }
    let changes = status::row_changes(row, event);
    core.commit_agent(saved, state, changes, user, result)
        .map(drop)
}

#[cfg(test)]
mod tests;
