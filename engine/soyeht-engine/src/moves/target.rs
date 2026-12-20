//! `move.target.check`: what this engine answers before a move is begun, the target's side of
//! the sheet (contract 26, sections 7.1 and 9.2).
//!
//! It lists the open workspaces whose folder is a clone of the same repository, and apart those
//! over another origin, and says what would refuse a move now: no such project, a harness that
//! is not installed or not signed in, a project that is not trusted, no room, too many moves.
//! The key only chooses what to show; git is the proof, at `move.materialize`.

use super::{
    check::finding,
    manifest::{BRANCH_BYTES, MAX_TEXT_BYTES, plain},
    refused_by_target, repo_key,
};
use crate::{
    agents::catalog::{SetupProbe, probe_setup},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
    project_trust,
};
use soyeht_protocol::{
    HarnessSetupState, MoveFinding, MoveRefusal, MoveSide, MoveState, MoveTargetCheckParams,
    MoveTargetCheckResult, MoveWorkspace, ProjectTrust, limits,
};
use soyeht_store::moves;
use soyeht_vcs::carry::{BranchKind, Identity, expect_branch, identify, is_move_id, is_object_id};
use std::{path::PathBuf, time::Duration};

/// Reading every open workspace's repository, one git call each.
const DEADLINE: Duration = Duration::from_secs(30);
/// The id the plan of a branch is made with when the request has none: the kind of branch is
/// told, its name is not.
const NO_MOVE_ID: &str = "unnamed";

/// An open workspace, as the check reads it under the lock.
#[derive(Clone)]
pub(super) struct Candidate {
    pub(super) workspace_id: String,
    pub(super) name: String,
    pub(super) path: String,
    pub(super) trust: ProjectTrust,
}

/// What the check reads off the lock: the repository of each candidate's folder, in the order of
/// the candidates, and the room the data folder has.
pub(super) struct Probe {
    pub(super) identities: Vec<Option<Identity>>,
    pub(super) available: u64,
    /// The branch the session would arrive on in each candidate, when the request names one.
    arrives: Vec<Option<String>>,
    /// What the look for the move's harness found; `None` when the catalogue does not list it.
    harness: Option<SetupProbe>,
}

/// The branch a `move.target.check` asks about: the repository it is in, and what names the
/// branch the session arrives on.
pub(super) struct Wanted {
    repo_key: String,
    branch: String,
    head: Option<String>,
    move_id: Option<String>,
}

/// What this engine says of the harness of the move: its setup, and why it cannot run the agent,
/// if it cannot. A harness the catalogue does not list is one this machine cannot start.
pub(super) fn harness_of(core: &Core, probe: &Probe) -> (HarnessSetupState, Option<MoveRefusal>) {
    let state = setup_of(core, probe.harness.as_ref());
    let refusal = refusal_of(&state);
    (state, refusal)
}

fn setup_of(core: &Core, found: Option<&SetupProbe>) -> HarnessSetupState {
    found
        // ignored: a setup that cannot be read is one this machine cannot start the harness from
        .and_then(|found| core.setup_state_of(found).ok())
        .unwrap_or(HarnessSetupState::NotInstalled)
}

fn refusal_of(state: &HarnessSetupState) -> Option<MoveRefusal> {
    match state {
        HarnessSetupState::Ready => None,
        HarnessSetupState::NotInstalled => Some(MoveRefusal::HarnessNotInstalled),
        _ => Some(MoveRefusal::HarnessNeedsLogin),
    }
}

/// Why the harness cannot run the agent of a move that has arrived, looked at when it starts.
pub(super) fn harness_refusal(core: &Core, harness: &str) -> Option<MoveRefusal> {
    // ignored: a harness the catalogue does not list is one this machine cannot start
    let found = probe_setup(&core.directory, harness).ok();
    refusal_of(&setup_of(core, found.as_ref()))
}

/// The moves this engine has open: a committed source no longer counts (section 8.4).
pub(super) fn active(core: &Core) -> Result<usize> {
    Ok(moves::open(&core.store)
        .map_err(errors::storage)?
        .iter()
        .filter(|row| !(row.side == MoveSide::Source && row.state == MoveState::Committed))
        .count())
}

/// The open workspaces with the trust of each folder.
pub(super) fn candidates(core: &Core) -> Result<Vec<Candidate>> {
    core.store
        .workspaces()
        .map_err(errors::storage)?
        .into_iter()
        .map(|workspace| candidate_of(core, workspace))
        .collect()
}

/// A workspace with the trust of its folder.
pub(super) fn candidate_of(
    core: &Core,
    workspace: soyeht_protocol::Workspace,
) -> Result<Candidate> {
    Ok(Candidate {
        trust: project_trust::project_trust(&core.store, &workspace.path)?,
        workspace_id: workspace.workspace_id,
        name: workspace.name,
        path: workspace.path,
    })
}

/// Reads the repository of every candidate, and the room the data folder has, off the lock.
pub(super) fn probe(
    candidates: &[Candidate],
    data: &std::path::Path,
    harness: &str,
    wanted: Option<&Wanted>,
) -> Result<Probe> {
    let available = soyeht_platform::fs::available_space(data).map_err(errors::io)?;
    let rules = super::rules();
    let identities: Vec<Option<Identity>> = candidates
        .iter()
        .map(
            |candidate| match identify(&PathBuf::from(&candidate.path), &rules) {
                Ok(found) => found,
                // A folder git cannot read is a folder that is not this project; the person is not
                // asked to read why.
                Err(error) => {
                    soyeht_platform::log::failure(
                        "engine.move_identify_failed",
                        &super::check::failure(error),
                    );
                    None
                }
            },
        )
        .collect();
    let arrives = candidates
        .iter()
        .zip(&identities)
        .map(|(candidate, identity)| arrival_branch(candidate, identity.as_ref(), wanted, &rules))
        .collect();
    // ignored: a harness the catalogue does not list is one this machine cannot start
    let harness = probe_setup(data, harness).ok();
    Ok(Probe {
        arrives,
        identities,
        available,
        harness,
    })
}

/// The branch the session arrives on in a workspace over the move's repository: its own name, or a
/// move branch when that one is in use. A move branch is named by the id of the move, so with no
/// id it is not told.
fn arrival_branch(
    candidate: &Candidate,
    identity: Option<&Identity>,
    wanted: Option<&Wanted>,
    rules: &soyeht_vcs::carry::Rules,
) -> Option<String> {
    let (wanted, identity) = (wanted?, identity?);
    if key_of(identity).as_deref() != Some(wanted.repo_key.as_str()) {
        return None;
    }
    let id = wanted.move_id.as_deref().unwrap_or(NO_MOVE_ID);
    let plan = match expect_branch(
        &PathBuf::from(&candidate.path),
        rules,
        id,
        &wanted.branch,
        wanted.head.as_deref(),
    ) {
        Ok(plan) => plan,
        Err(error) => {
            soyeht_platform::log::failure(
                "engine.move_branch_expect_failed",
                &super::check::failure(error),
            );
            return None;
        }
    };
    let unnamed = plan.kind == BranchKind::MoveBranch && wanted.move_id.is_none();
    (!unnamed).then_some(plan.name)
}

/// The repository key of a folder's identity, when it has an origin.
pub(super) fn key_of(identity: &Identity) -> Option<String> {
    identity.origin.as_deref().map(repo_key::of)
}

fn workspace_of(
    candidate: &Candidate,
    identity: &Identity,
    harness: &HarnessSetupState,
    arrives_on: Option<String>,
) -> MoveWorkspace {
    MoveWorkspace {
        arrives_on,
        workspace_id: candidate.workspace_id.clone(),
        name: candidate.name.clone(),
        folder: candidate.path.clone(),
        trust: candidate.trust.clone(),
        harness: harness.clone(),
        origin: identity
            .origin
            .as_deref()
            .map(repo_key::without_credentials),
    }
}

/// The texts the request adds for the branch are what git is asked about: held to what a manifest
/// holds.
fn wanted_is_plain(request: &MoveTargetCheckParams) -> Result<()> {
    if let Some(branch) = &request.branch {
        plain(branch, BRANCH_BYTES, "The branch")?;
    }
    if request
        .head
        .as_deref()
        .is_some_and(|head| !is_object_id(head))
    {
        return Err(errors::invalid("The head of a move is a full object name"));
    }
    if request.move_id.as_deref().is_some_and(|id| !is_move_id(id)) {
        return Err(errors::invalid(
            "A move id holds lower-case letters, digits, - and _",
        ));
    }
    if let Some(engine) = &request.source_engine_id {
        plain(engine, MAX_TEXT_BYTES, "The engine")?;
    }
    Ok(())
}

/// Whether this engine moved a session of this repository and branch to the engine the request
/// names before: the move is a move back. Not told without both.
fn came_back(core: &Core, request: &MoveTargetCheckParams) -> Result<Option<bool>> {
    let (Some(branch), Some(source)) = (&request.branch, &request.source_engine_id) else {
        return Ok(None);
    };
    let sent = moves::sent_to(&core.store, source, branch).map_err(errors::storage)?;
    Ok(Some(sent.iter().any(|row| {
        row.manifest
            .as_ref()
            .is_some_and(|manifest| manifest.repo_key == request.repo_key)
    })))
}

/// `move.target.check`.
pub(super) fn target_check(core: &Core, params: &serde_json::Value) -> Result<Outcome> {
    let request: MoveTargetCheckParams = model::typed_params(params)?;
    if request.repo_key.len() > MAX_TEXT_BYTES || request.origin.len() > MAX_TEXT_BYTES {
        return Err(errors::invalid(
            "A key or an origin is text of a limited size",
        ));
    }
    let estimated: u64 = request
        .estimated_bytes
        .parse()
        .map_err(|_| errors::invalid("The estimate is a number of bytes"))?;
    wanted_is_plain(&request)?;
    let busy = active(core)? >= limits::MOVE_ACTIVE;
    let found = candidates(core)?;
    let data = core.directory.clone();
    let listed = found.clone();
    let harness_name = request.harness.clone();
    let wanted = request.branch.clone().map(|branch| Wanted {
        repo_key: request.repo_key.clone(),
        branch,
        head: request.head.clone(),
        move_id: request.move_id.clone(),
    });
    let back = came_back(core, &request)?;
    Ok(Outcome::Offload(
        Offload::new(
            "Move target check timed out",
            DEADLINE,
            move || probe(&listed, &data, &harness_name, wanted.as_ref()),
            move |core, probe| {
                let probe = probe?;
                let (harness_state, harness) = harness_of(core, &probe);
                let answer = answer(
                    &request,
                    estimated,
                    &harness_state,
                    harness,
                    busy,
                    &found,
                    &probe,
                );
                let local = core.hooks.clone_local_origins();
                let answer = MoveTargetCheckResult {
                    move_back: back,
                    cloneable: super::clone::remote(&request.origin, local).then_some(true),
                    ..answer
                };
                Ok(Outcome::Reply(model::to_value(&answer)?))
            },
        )
        .concurrent(),
    ))
}

fn answer(
    request: &MoveTargetCheckParams,
    estimated: u64,
    harness_state: &HarnessSetupState,
    harness: Option<MoveRefusal>,
    busy: bool,
    found: &[Candidate],
    probe: &Probe,
) -> MoveTargetCheckResult {
    let mut workspaces = Vec::new();
    let mut other_origins = Vec::new();
    for ((candidate, identity), arrives) in found.iter().zip(&probe.identities).zip(&probe.arrives)
    {
        let Some(identity) = identity else { continue };
        let listed = workspace_of(candidate, identity, harness_state, arrives.clone());
        if key_of(identity).as_deref() == Some(request.repo_key.as_str()) {
            workspaces.push(listed);
        } else {
            other_origins.push(listed);
        }
    }
    let mut refusals: Vec<MoveFinding> = Vec::new();
    if workspaces.is_empty() {
        refusals.push(finding(MoveRefusal::RepositoryNotFound));
    }
    refusals.extend(harness.map(finding));
    if !workspaces.is_empty()
        && workspaces
            .iter()
            .all(|workspace| workspace.trust != ProjectTrust::Trusted)
    {
        refusals.push(finding(MoveRefusal::FolderNotTrusted));
    }
    if probe.available < estimated.saturating_mul(2) {
        refusals.push(finding(MoveRefusal::NoSpace));
    }
    if busy {
        refusals.push(finding(MoveRefusal::TooManyMoves));
    }
    MoveTargetCheckResult {
        move_back: None,
        ready: refusals.is_empty(),
        refusals,
        workspaces,
        other_origins,
        cloneable: None,
    }
}

/// The refusal of a move that clones its project: there is no folder to be trusted or over another
/// repository, so only the room decides here (the person's answer trusts the clone).
pub(super) fn clone_refusal(probe: &Probe, total: u64) -> Result<()> {
    if probe.available < total.saturating_mul(2) {
        return Err(refused_by_target(
            MoveRefusal::NoSpace,
            "There is no room for the move",
        ));
    }
    Ok(())
}

/// The refusal of a move to this machine that the repository, the trust and the room decide, in
/// the order of section 7.1, for `move.receive`: `identity` is what git says of the workspace's
/// folder, `same` the person's answer that it is the same project, `total` the bytes of the move.
pub(super) fn receive_refusal(
    candidate: &Candidate,
    probe: &Probe,
    wanted: (&str, bool),
    total: u64,
) -> Result<()> {
    let (repo_key, same) = wanted;
    let Some(Some(identity)) = probe.identities.first() else {
        return Err(refused_by_target(
            MoveRefusal::RepositoryNotFound,
            "The workspace is not over a repository",
        ));
    };
    if !same && key_of(identity).as_deref() != Some(repo_key) {
        return Err(refused_by_target(
            MoveRefusal::RepositoryNotFound,
            "The workspace is over another repository",
        ));
    }
    if candidate.trust != ProjectTrust::Trusted {
        return Err(refused_by_target(
            MoveRefusal::FolderNotTrusted,
            "The folder is not trusted here",
        ));
    }
    if probe.available < total.saturating_mul(2) {
        return Err(refused_by_target(
            MoveRefusal::NoSpace,
            "There is no room for the move",
        ));
    }
    Ok(())
}
