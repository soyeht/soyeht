//! The files a prompt carries, as the agent takes them: read off the Core lock (ADR 0079) when the
//! prompt is next, then sent with it.

use super::{native_error, state::State};
use crate::{
    core::Core,
    errors::Result,
    streak::{Streak, first_failure, recovered},
};
use serde_json::Value;
use soyeht_acp::prompt::{self, PromptCapabilities, PromptFile};
use soyeht_protocol::PromptItem;
use std::sync::{Arc, Mutex};

/// The bytes of each file of a prompt that goes inline, in order.
pub(super) type Contents = Vec<Option<Vec<u8>>>;

/// What was read for the prompt of this generation and id.
pub(super) struct Read {
    prompt: (u32, String),
    contents: Contents,
}

fn capabilities(state: &State) -> PromptCapabilities {
    state
        .initialized
        .as_ref()
        .map(|initialized| initialized.prompt_capabilities)
        .unwrap_or_default()
}

fn files(prompt: &PromptItem) -> Result<Vec<PromptFile<'_>>> {
    prompt
        .attachments
        .iter()
        .flatten()
        .map(PromptFile::from_attachment)
        .collect::<std::result::Result<_, _>>()
        .map_err(native_error)
}

/// The contents of the files of `prompt`, the next one of `pane`. Only files this agent could take
/// inline are read. `None` while they are being read: the prompt stays the next one until then.
pub(super) fn contents(
    core: &mut Core,
    (pane, generation): (&str, u32),
    state: &State,
    prompt: &PromptItem,
) -> Result<Option<Contents>> {
    let capabilities = capabilities(state);
    let wanted: Vec<_> = files(prompt)?
        .iter()
        .map(|file| {
            file.needs_contents(capabilities)
                .then(|| file.path.to_owned())
        })
        .collect();
    if wanted.iter().all(Option::is_none) {
        return Ok(Some(vec![None; wanted.len()]));
    }
    let prompt = (generation, prompt.prompt_id.clone());
    if let Some(read) = taken(core, pane, &prompt) {
        return Ok(Some(read));
    }
    let job = format!("agent.prompt_read:{pane}");
    if !core.background.accepts(&job) {
        return Ok(None);
    }
    let (hooks, owner, asked) = (Arc::clone(&core.hooks), pane.to_owned(), prompt.clone());
    core.background.run_alone(&job);
    core.spawn_prompt_background(
        job,
        move || {
            hooks.before_disk_work("session/prompt");
            let read = |path: Option<String>| path.and_then(|path| read_inline_candidate(&path));
            Ok(wanted.into_iter().map(read).collect())
        },
        move |core, contents: Result<Contents>| {
            if let Some(agent) = core.agents.get_mut(&owner) {
                agent.prompt_files = Some(Read {
                    prompt: asked,
                    contents: contents?,
                });
                agent.idle.touch();
            }
            Ok(())
        },
        |_| true,
    )?;
    Ok(taken(core, pane, &prompt))
}

/// What was read for `prompt`. What was read for another one is of no use any more.
fn taken(core: &mut Core, pane: &str, prompt: &(u32, String)) -> Option<Contents> {
    let read = core.agents.get_mut(pane)?.prompt_files.take()?;
    (read.prompt == *prompt).then_some(read.contents)
}

/// The `session/prompt` parameters for a queued prompt of the pane named `pane_name`. A file with
/// no contents is linked.
pub(super) fn payload(
    state: &State,
    session: &str,
    prompt: &PromptItem,
    pane_name: &str,
    contents: &Contents,
) -> Result<Value> {
    let files: Vec<_> = files(prompt)?
        .into_iter()
        .zip(contents.iter().map(Option::as_deref))
        .collect();
    prompt::prompt_with_files(
        session,
        &super::peer::native_text(prompt, pane_name),
        &files,
        capabilities(state),
    )
    .map_err(native_error)
}

/// The bytes of an attachment to send inline, when it is small enough and readable. One that
/// cannot be read goes by reference instead; the first such failure, and each change of kind, is
/// logged.
fn read_inline_candidate(path: &str) -> Option<Vec<u8>> {
    use soyeht_platform::log::{self, Failure as _};
    use std::io::Read;
    static UNREADABLE: Mutex<Streak> = Mutex::new(Streak::once());
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| {
        file.take(soyeht_protocol::limits::ACP_MESSAGE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
    });
    if let Err(error) = read {
        if first_failure(&UNREADABLE, &error.failure_kind()) {
            log::failure("engine.attachment_read_failed", &error);
        }
        return None;
    }
    recovered(&UNREADABLE);
    (bytes.len() <= soyeht_protocol::limits::ACP_MESSAGE_BYTES).then_some(bytes)
}
