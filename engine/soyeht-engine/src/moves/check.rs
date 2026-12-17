//! `move.check`: what the sheet shows before the person presses Move (contract 26, sections 7.2
//! and 9.2). It reads, and changes nothing: no turn is stopped and no file is touched.
//!
//! The facts about the pane are copied under the Core lock. The folder is read by git off it
//! (ADR 0079), and the answer is made once that is done.

use super::repo_key;
use crate::{
    agents::state::State,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
};
use serde_json::Value;
use soyeht_protocol::{
    ConfigValue, MoveCheckParams, MoveCheckResult, MoveFileList, MoveFinding, MoveLeftBehind,
    MoveRefusal, MoveState, MoveSummary, MoveWarning, MoveWarningKind, Pane, PaneMode,
    client_policy::REQUEST_TIMEOUT_MS,
};
use soyeht_vcs::carry::{self, Inspection, LeftBehind, Listing, Operation, Refusal};
use std::{path::PathBuf, time::Duration};

/// What `move.check` copies of the pane under the Core lock.
pub(super) struct Facts {
    pub(super) folder: PathBuf,
    pub(super) harness: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) mode: Option<String>,
    pub(super) turn_running: bool,
    /// The refusals the engine knows without reading the folder.
    pub(super) refusals: Vec<MoveFinding>,
    pub(super) warnings: Vec<MoveWarning>,
}

/// What is known of a pane before its folder is read.
pub(super) enum Known {
    Facts(Box<Facts>),
    /// The pane is refused for one reason that needs no folder.
    Settled(MoveRefusal),
}

pub(super) fn finding(reason: MoveRefusal) -> MoveFinding {
    MoveFinding {
        reason,
        subject: None,
        size: None,
        limit: None,
    }
}

fn named(reason: MoveRefusal, subject: String) -> MoveFinding {
    MoveFinding {
        subject: Some(subject),
        ..finding(reason)
    }
}

fn operation_name(operation: Operation) -> &'static str {
    match operation {
        Operation::Rebase => "rebase",
        Operation::Merge => "merge",
        Operation::CherryPick => "cherry-pick",
        Operation::Revert => "revert",
        Operation::Bisect => "bisect",
    }
}

/// The reason, and what fills its words, of a folder that cannot be carried exactly.
pub(super) fn refusal_finding(refusal: Refusal) -> MoveFinding {
    match refusal {
        Refusal::NoRepository => finding(MoveRefusal::NoRepository),
        Refusal::NoCommits => finding(MoveRefusal::NoCommits),
        Refusal::DetachedHead => finding(MoveRefusal::DetachedHead),
        Refusal::NoOrigin => finding(MoveRefusal::NoOrigin),
        Refusal::GitBusy(operation) => {
            named(MoveRefusal::GitBusy, operation_name(operation).into())
        }
        Refusal::Conflicts => finding(MoveRefusal::Conflicts),
        Refusal::NestedRepository(folder) => named(MoveRefusal::NestedRepository, folder),
        Refusal::SubmoduleUnpushed(name) => named(MoveRefusal::SubmoduleUnpushed, name),
        Refusal::LfsUnpushed => finding(MoveRefusal::LfsUnpushed),
        Refusal::TooLarge { bytes, limit } => MoveFinding {
            size: Some(bytes.to_string()),
            limit: Some(limit.to_string()),
            ..finding(MoveRefusal::TooLarge)
        },
    }
}

fn file_list(listing: &Listing) -> MoveFileList {
    MoveFileList {
        names: listing.names.clone(),
        count: u32::try_from(listing.names.len() + listing.more).unwrap_or(u32::MAX),
    }
}

pub(super) fn left_behind(left: &LeftBehind) -> MoveLeftBehind {
    MoveLeftBehind {
        ignored: u32::try_from(left.ignored).unwrap_or(u32::MAX),
        large: file_list(&left.large),
        secret: file_list(&left.secrets),
    }
}

/// The pane's folder inside the repository as the wire writes it, or none at the root.
pub(super) fn subfolder(path: &std::path::Path) -> Option<String> {
    let text = path.to_string_lossy().replace('\\', "/");
    (!text.is_empty()).then_some(text)
}

pub(super) fn count(files: usize) -> u32 {
    u32::try_from(files).unwrap_or(u32::MAX)
}

fn summary(facts: &Facts, inspection: &Inspection) -> MoveSummary {
    MoveSummary {
        branch: inspection.branch.clone(),
        head: inspection.head.clone(),
        repo_key: repo_key::of(&inspection.origin),
        origin: Some(repo_key::without_credentials(&inspection.origin)),
        subfolder: subfolder(&inspection.subfolder),
        changed_files: count(inspection.changed_files),
        new_files: count(inspection.new_files),
        left_behind: left_behind(&inspection.left_behind),
        estimated_bytes: inspection.work_bytes.to_string(),
        harness: facts.harness.clone(),
        model: facts.model.clone(),
        effort: facts.effort.clone(),
        mode: facts.mode.clone(),
        turn_running: facts.turn_running,
        // The harness's own session moves only where its adapter says how it is stored, and no
        // adapter does yet (contract 26, section 13, slice M10).
        native_likely: false,
    }
}

pub(super) fn effort_of(state: &State) -> Option<String> {
    state
        .options
        .values
        .iter()
        .find(|option| option.is_effort())
        .and_then(|option| match &option.current_value {
            ConfigValue::V0(value) => Some(value.clone()),
            ConfigValue::V1(_) => None,
        })
}

/// Whether another open pane works in `folder`: its terminal or agent runs there, or its editor
/// is over it. Its changes after the move starts do not travel.
fn works_in(pane: &Pane, folder: &str) -> bool {
    match pane.mode {
        PaneMode::Agent | PaneMode::Terminal => pane.cwd == folder,
        PaneMode::Editor => pane.project_path.as_deref() == Some(folder),
        PaneMode::Web | PaneMode::Writing => false,
    }
}

/// What is known of the pane without reading its folder, or the whole answer when that is
/// enough: a pane that is not an agent's, or one a move already holds.
pub(super) fn facts(core: &Core, pane_id: &str) -> Result<Known> {
    let pane = &core
        .panes
        .get(pane_id)
        .filter(|running| !running.stored.closed)
        .ok_or_else(|| errors::not_found("Pane not found"))?
        .stored
        .pane;
    let settled = |reason| Ok(Known::Settled(reason));
    let Some(running) = core.agents.get(pane_id) else {
        return settled(MoveRefusal::NotAnAgentPane);
    };
    if pane.mode != PaneMode::Agent {
        return settled(MoveRefusal::NotAnAgentPane);
    }
    if let Some(held) = &pane.r#move {
        return settled(if held.state == MoveState::Committed {
            MoveRefusal::AlreadyMoved
        } else {
            MoveRefusal::AlreadyMoving
        });
    }
    let state = &running.state;
    let mut refusals = Vec::new();
    let turn_running = state.active.is_some();
    if turn_running {
        refusals.push(finding(MoveRefusal::TurnRunning));
    }
    if core
        .store
        .active_task_for_pane(pane_id)
        .map_err(errors::storage)?
        .is_some()
    {
        refusals.push(finding(MoveRefusal::OwnsTask));
    }
    if crate::agents::subagents::any_running(state) {
        refusals.push(finding(MoveRefusal::HasHelpers));
    }
    let shared = core.panes.values().any(|other| {
        !other.stored.closed
            && other.stored.pane.pane_id != pane_id
            && works_in(&other.stored.pane, &pane.cwd)
    });
    let warnings = shared
        .then_some(MoveWarning {
            kind: MoveWarningKind::FolderShared,
            subject: None,
            original: None,
        })
        .into_iter()
        .collect();
    Ok(Known::Facts(Box::new(Facts {
        folder: PathBuf::from(&pane.cwd),
        harness: state.launch.id.clone(),
        model: state.options.current_model().map(str::to_owned),
        effort: effort_of(state),
        mode: state
            .options
            .current_mode()
            .map(str::to_owned)
            .or_else(|| state.mode.clone()),
        turn_running,
        refusals,
        warnings,
    })))
}

/// `move.check`: the refusals of contract 26, section 7.2, the warnings, and the facts the
/// sheet shows.
pub(super) fn check(core: &Core, params: &Value) -> Result<Outcome> {
    let request: MoveCheckParams = model::typed_params(params)?;
    let facts = match facts(core, &request.pane_id)? {
        Known::Facts(facts) => *facts,
        Known::Settled(reason) => {
            let answer = MoveCheckResult {
                movable: false,
                refusals: vec![finding(reason)],
                warnings: Vec::new(),
                summary: None,
            };
            return Ok(Outcome::Reply(model::to_value(&answer)?));
        }
    };
    let folder = facts.folder.clone();
    Ok(Outcome::Offload(
        Offload::new(
            "Move check timed out",
            Duration::from_millis(REQUEST_TIMEOUT_MS),
            move || Ok(carry::inspect(&folder, &super::rules())),
            move |_, inspected| {
                let answer = answer(facts, inspected?)?;
                Ok(Outcome::Reply(model::to_value(&answer)?))
            },
        )
        .concurrent(),
    ))
}

/// What a failed read of the folder says to the person, when git has a reason for it: the
/// refusal, or a path that would not be safe. Any other failure is the engine's own.
pub(super) fn refusal_of(error: carry::Error) -> Result<MoveFinding> {
    match error {
        carry::Error::Refused(refusal) => Ok(refusal_finding(refusal)),
        carry::Error::UnsafePath(name) => Ok(named(MoveRefusal::UnsafePath, name)),
        other => Err(failure(other)),
    }
}

/// The engine's error for a read of the folder that failed for a reason of its own.
pub(super) fn failure(error: carry::Error) -> errors::Error {
    match error {
        carry::Error::Command(error) => errors::Error::Vcs(error),
        other => errors::internal(other.to_string()),
    }
}

/// The answer once the folder has been read: its refusal, when git has one, or what it holds.
fn answer(facts: Facts, inspected: carry::Result<Inspection>) -> Result<MoveCheckResult> {
    let mut refusals = facts.refusals.clone();
    let mut summary_of = None;
    match inspected {
        Ok(inspection) => summary_of = Some(summary(&facts, &inspection)),
        Err(error) => refusals.push(refusal_of(error)?),
    }
    Ok(MoveCheckResult {
        movable: refusals.is_empty(),
        refusals,
        warnings: facts.warnings,
        summary: summary_of,
    })
}
