//! The arrival: the pane `move.materialize` makes, complete and not started (contract 26,
//! sections 5.2, 6.3, 6.4 and 7.1).
//!
//! Everything the arrival holds is written in one change: the pane, the conversation the source
//! sent, the queue it sent (paused, since it is text from another computer), the answer about the
//! worktree's trust, and the move's row. The agent's process is not started: that is `move.start`,
//! after the source committed.

use super::{artifacts::TRANSCRIPT_VERSION, status};
use crate::{
    agents::{mode_ceiling::ModeCeiling, registry::PreparedHarness, state::State, transcript},
    core::Core,
    errors::{self, Result},
    model::{self, StoredPane},
    panes::persist_new_pane,
    ports::StorePort,
    project_trust::root_of,
    screen::Screen,
    text_reduction,
};
use serde::Deserialize;
use serde_json::{Value, json};
use soyeht_protocol::{
    MoveManifest, MoveWarning, MoveWarningKind, PaneCreateParams, PaneState, ProjectTrust,
    ProjectTrustChangedDraft, PromptAttachment, PromptItem, TranscriptKind, TranscriptMessage,
    TranscriptRole, limits,
};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::{BranchKind, BranchPlan, LfsLeft};
use uuid::Uuid;

/// The transcript artifact, as the source wrote it.
#[derive(Deserialize)]
pub(super) struct Document {
    version: u32,
    messages: Vec<TranscriptMessage>,
    queue: Vec<PromptItem>,
}

impl Document {
    /// Reads the artifact a stranger sent: the document of its version, or nothing.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let document: Self = serde_json::from_slice(bytes)
            .map_err(|_| errors::invalid("The transcript of the move is not a transcript"))?;
        if document.version != TRANSCRIPT_VERSION {
            return Err(errors::invalid(
                "The transcript of the move is of another version",
            ));
        }
        Ok(document)
    }
}

/// What the work off the lock leaves for the arrival.
pub(super) struct Landing {
    /// The worktree the move made.
    pub(super) worktree: String,
    /// The folder the pane works in: the worktree, and the subfolder the source worked in.
    pub(super) cwd: String,
    pub(super) plan: BranchPlan,
    pub(super) document: Document,
    /// The large files the worktree holds as pointers, when it does.
    pub(super) lfs: Option<LfsLeft>,
    /// The harness of the pane, whose program was read off the lock.
    pub(super) harness: PreparedHarness,
}

/// The messages the arrival opens with: the source's, in the order of this pane's own sequence
/// (the source's clock and numbers decide nothing), then a marker that says where they come from.
fn import(
    state: &mut State,
    generation: u32,
    document: &mut Document,
    from: &str,
) -> Result<Vec<TranscriptMessage>> {
    let mut messages = Vec::with_capacity(document.messages.len() + 1);
    for mut message in std::mem::take(&mut document.messages) {
        // What names something of the source (a prompt, a helper, another message) names nothing
        // here.
        message.local_id = Uuid::new_v4().to_string();
        message.generation = generation;
        message.seq = state.message_sequence()?.to_string();
        message.complete = true;
        message.prompt_id = None;
        message.agent_message = None;
        message.subagent = None;
        message.subagent_id = None;
        messages.push(message);
    }
    messages.push(transcript::new_message(
        state,
        generation,
        TranscriptRole::System,
        TranscriptKind::System,
        format!("Moved here from {from}"),
        true,
    )?);
    Ok(messages)
}

/// Queues the source's prompts, paused: they run only when the person resumes the queue.
fn hold_queue(state: &mut State, document: &mut Document, at: &str) -> Result<()> {
    for prompt in std::mem::take(&mut document.queue) {
        state.enqueue_identified(
            Uuid::new_v4().to_string(),
            with_what_stayed(prompt.text, &prompt.attachments.unwrap_or_default()),
            prompt.origin,
            at.to_owned(),
        )?;
    }
    state.queue_paused = !state.queue.is_empty();
    Ok(())
}

/// The text of a prompt that waited, with the names of its files: they stay on the source, and
/// neither the person nor the agent would know. A text with no room for the note goes without it.
fn with_what_stayed(text: String, attachments: &[PromptAttachment]) -> String {
    if attachments.is_empty() {
        return text;
    }
    let names: Vec<String> = attachments
        .iter()
        .map(|file| file.name.replace(char::is_control, " "))
        .collect();
    let noted = format!(
        "{text}\n\n(Attached files that did not move: {})",
        names.join(", ")
    );
    if noted.len() > limits::PROMPT_BYTES {
        return text;
    }
    noted
}

fn create_params(row: &MoveRow, manifest: &MoveManifest, cwd: &str) -> Result<PaneCreateParams> {
    let workspace = errors::required(row.workspace_id.clone(), "The move has no workspace")?;
    model::typed_params(&json!({
        "workspaceId": workspace,
        "mode": "agent",
        "cwd": cwd,
        "name": text_reduction::name(&manifest.pane.name),
        "harness": manifest.pane.harness,
        "model": manifest.pane.model,
        "effort": manifest.pane.effort,
        "permissionMode": manifest.pane.mode,
        "idempotencyKey": Uuid::new_v4().to_string(),
    }))
}

/// The warnings the arrival ends with that the engine knows when it makes it.
fn warnings(landing: &Landing, trust_kept: bool) -> Vec<MoveWarning> {
    let plan = &landing.plan;
    let mut found = Vec::new();
    if plan.kind == BranchKind::MoveBranch {
        found.push(MoveWarning {
            kind: MoveWarningKind::BranchInUse,
            subject: Some(plan.name.clone()),
            original: Some(plan.original.clone()),
        });
    }
    if !trust_kept {
        found.push(MoveWarning {
            kind: MoveWarningKind::WorktreeUntrusted,
            subject: None,
            original: None,
        });
    }
    if let Some(left) = &landing.lfs {
        found.push(MoveWarning {
            kind: MoveWarningKind::LfsPointers,
            subject: left.server.clone(),
            original: None,
        });
    }
    found
}

/// Makes the arrival pane and moves the row to `arrived`, in one change. `trust` is the answer
/// the person gave for the worktree, already judged: the folder it came from is trusted and the
/// request's role may decide it.
pub(super) fn store(core: &mut Core, row: MoveRow, landing: Landing, trust: bool) -> Result<()> {
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest")?;
    let create = create_params(&row, &manifest, &landing.cwd)?;
    let (saved, agent, screen) =
        core.unstarted_agent_pane(&create, landing.harness.clone(), &landing.cwd)?;
    let session = core.directory.join("sessions").join(&saved.pane.pane_id);
    let stored = arrive(core, row, landing, trust, (saved, agent, screen));
    if stored.is_err() {
        // The pane was not stored, so nothing will ever close it: the folder its screen opened
        // goes with the failure (the screen is closed by now, it was dropped with the error).
        // The removal walks a folder, so it runs off the Core lock.
        let key = format!("move-session-remove:{}", session.display());
        let queued = core.spawn_background(
            key,
            move || match std::fs::remove_dir_all(&session) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(errors::io(error)),
            },
            |_, removed| {
                errors::log_if_failed("engine.move_session_not_removed", removed);
                Ok(())
            },
        );
        errors::log_if_failed("engine.move_session_not_queued", queued);
    }
    stored
}

/// The change that stores the arrival, with the pane [`Core::unstarted_agent_pane`] made.
fn arrive(
    core: &mut Core,
    mut row: MoveRow,
    mut landing: Landing,
    trust: bool,
    (mut saved, mut agent, screen): (StoredPane, State, Screen),
) -> Result<()> {
    if core.hooks.fail_move_arrival() {
        return Err(errors::invalid("The arrival could not be stored"));
    }
    // Nothing the source says raises the mode above what a person gave here (section 6.3).
    agent.mode_ceiling = Some(ModeCeiling::below_full_access());
    let pane_id = saved.pane.pane_id.clone();
    let at = core.timestamp();
    let messages = import(
        &mut agent,
        saved.pane.generation,
        &mut landing.document,
        &row.peer.name,
    )?;
    hold_queue(&mut agent, &mut landing.document, &at)?;
    row.state = soyeht_protocol::MoveState::Arrived;
    row.reason = None;
    row.pane_id = Some(pane_id.clone());
    row.branch = Some(landing.plan.name.clone());
    row.updated_unix = core.now_unix();
    let warned = warnings(&landing, trust);
    saved.pane.r#move = Some(soyeht_protocol::PaneMove {
        at: status::rfc3339(row.updated_unix),
        // The agent has not started: the pane keeps what the target warned of until it does, and
        // then it is the arrival's (section 10.2).
        warnings: Some(warned.clone()).filter(|warned| !warned.is_empty()),
        ..status::pane_move(&row)
    });
    saved.pane.state = PaneState::Idle;
    saved.pane.phrase = format!("Arrived from {}", row.peer.name);
    saved.pane.agent = Some(agent.public(core.now_ms()));
    let mut events = vec![model::pane_created(&saved.pane)?];
    let roots = [root_of(&landing.worktree), root_of(&landing.cwd)];
    if trust {
        // The answer is about the worktree's folder: the clients hear of the workspaces that are
        // open on it, which the arrival's own, on the repository, is not (contract 26, section 7.1).
        let opened: Vec<String> = core
            .store
            .workspaces()
            .map_err(errors::storage)?
            .into_iter()
            .filter(|other| roots.contains(&root_of(&other.path)))
            .map(|other| other.workspace_id)
            .collect();
        if !opened.is_empty() {
            events.push(model::pending(&ProjectTrustChangedDraft {
                workspace_ids: opened,
                trust: ProjectTrust::Trusted,
            })?);
        }
    }
    events.push(status::updated_with(&row, false, Some(warned))?);
    let (stored, kept) = (saved.clone(), agent.clone());
    let mutation = StorePort::mutate(
        &mut core.store,
        "engine-move",
        &Uuid::new_v4().to_string(),
        "arrival",
        |tx| {
            persist_new_pane(tx, &stored, Some(&kept))?;
            for message in &messages {
                soyeht_store::agents::save_message(tx, &pane_id, message)?;
            }
            for prompt in &kept.queue {
                soyeht_store::agents::enqueue_prompt(tx, &pane_id, prompt)?;
            }
            if trust {
                for root in &roots {
                    soyeht_store::project_trust::decide(
                        tx,
                        root,
                        &soyeht_protocol::ProjectTrustChoice::Trusted,
                    )?;
                }
            }
            moves::save(tx, &row)?;
            Ok((Value::Null, events))
        },
    )
    .map_err(errors::storage)?;
    core.publish(&mutation.events)?;
    core.adopt_unstarted_pane(saved, agent, screen);
    Ok(())
}

/// Closes the arrival pane in the change that ends the move: nothing ran in it, so there is no
/// turn to end and no process to close.
pub(super) fn close(
    core: &mut Core,
    pane: &str,
    row: &MoveRow,
    event: (String, Value),
    user: Option<(&str, &str, &Value)>,
    result: Value,
) -> Result<()> {
    let mut saved = core.pane(pane)?.stored.clone();
    let state = core.agent_state(pane)?;
    saved.pane.r#move = None;
    saved.pane.state = PaneState::Dead;
    saved.pane.phrase = "The move was cancelled".into();
    let mut changes = crate::agents::Changes {
        moves: Some(row.clone()),
        events: vec![event],
        setup_unaffected: true,
        ..crate::agents::Changes::default()
    };
    changes.workspace_layout = core.prepare_pane_close(&mut saved, &mut changes.events)?;
    core.commit_agent(saved, state, changes, user, result)?;
    core.finish_close(pane)
}

#[cfg(test)]
mod tests;
