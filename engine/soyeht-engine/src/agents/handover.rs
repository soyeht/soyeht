//! The continuation package (contract 01): the last messages of a pane's conversation, as the
//! prompt that tells a new session where the old one stopped. A harness switch sends it to the
//! harness it switches to, and a session that was lost sends it to the new session of its pane.

use super::{native_error, state::State};
use crate::model::StoredPane;
use crate::{
    errors::{self, Result},
    ports::StorePort,
    tasks::ports::TaskStorePort,
};
use soyeht_acp::continuation::{self, Fields, Message, Role};
use soyeht_protocol::{PromptOrigin, TranscriptKind, TranscriptRole, limits};

pub(super) const TEMPLATE: &str =
    include_str!("../../../../docs/contracts/prompts/harness-switch.en.md");

/// The package and how many messages it holds, or `None` when the pane has said nothing yet.
/// `with_queue` adds the prompts still queued as pending messages: a switch carries them in the
/// package; a lost session leaves them queued, to run after it.
pub(super) fn package(
    store: &(impl StorePort + TaskStorePort),
    pane: &str,
    cwd: &str,
    state: &State,
    next_name: &str,
    with_queue: bool,
) -> Result<Option<(String, usize)>> {
    let page = store
        .agent_transcript(pane, None, limits::TRANSCRIPT_PAGE_MESSAGES)
        .map_err(errors::storage)?;
    let mut owned: Vec<(Role, continuation::State, String)> = page
        .items
        .into_iter()
        .filter(|message| message.complete && message.kind == TranscriptKind::Message)
        .filter_map(|message| match message.role {
            TranscriptRole::User => {
                Some((Role::User, continuation::State::Delivered, message.text))
            }
            TranscriptRole::Assistant => Some((
                Role::Assistant,
                continuation::State::Delivered,
                message.text,
            )),
            TranscriptRole::System => None,
        })
        .collect();
    if with_queue {
        owned.extend(state.queue.iter().map(|prompt| {
            (
                Role::User,
                continuation::State::Pending,
                prompt.text.clone(),
            )
        }));
    }
    if owned.is_empty() {
        return Ok(None);
    }
    let messages = owned
        .iter()
        .map(|(role, status, text)| Message {
            role: *role,
            state: *status,
            text,
        })
        .collect::<Vec<_>>();
    let task = TaskStorePort::active_task_for_pane(store, pane).map_err(errors::storage)?;
    continuation::build_with_receipt(
        TEMPLATE,
        Fields {
            previous_harness: &state.launch.name,
            new_harness: next_name,
            task_title: task.as_ref().map(|task| task.title.as_str()),
            worktree_path: Some(cwd),
            branch: None,
            transcript_path: None,
            messages: &messages,
        },
    )
    .map(|built| Some((built.text, built.included_messages)))
    .map_err(native_error)
}

/// Queues the continuation package of the pane ahead of everything else, so the new session
/// runs it first. `false` when the pane had no messages or its queue was full.
pub(super) fn carry_latest_messages(
    store: &(impl StorePort + TaskStorePort),
    timestamp: &str,
    state: &mut State,
    saved: &StoredPane,
) -> Result<bool> {
    let name = state.launch.name.clone();
    let Some((package, _)) = package(
        store,
        &saved.pane.pane_id,
        &saved.pane.cwd,
        state,
        &name,
        false,
    )?
    else {
        return Ok(false);
    };
    let queued = state.enqueue(package, PromptOrigin::Automatic, timestamp.to_owned());
    // A full queue leaves the new session without the package; the transcript says so.
    if queued.is_err() {
        return Ok(false);
    }
    state.queue.rotate_right(1);
    Ok(true)
}
