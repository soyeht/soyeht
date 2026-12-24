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
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

/// How long the files of a prompt may take to be read. The ones that are not there by then are
/// linked, so a disk that has stopped answering does not hold the queue of the pane for ever.
const READ_WAIT: Duration = Duration::from_secs(10);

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
            Ok(read_in_time(wanted, READ_WAIT, read_inline_candidate))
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

/// Reads each path of `wanted` with `read`, in order. A thread of its own does it, because a read
/// that the disk does not answer cannot be stopped: what is not read after `wait` has no contents.
fn read_in_time(
    wanted: Vec<Option<String>>,
    wait: Duration,
    read: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static,
) -> Contents {
    use soyeht_platform::log;
    let mut contents = vec![None; wanted.len()];
    let until = Instant::now() + wait;
    let (sender, receiver) = mpsc::channel();
    let reading = thread::Builder::new()
        .name("soyeht-prompt-read".into())
        .spawn(move || {
            for (index, path) in wanted.iter().enumerate() {
                let bytes = path.as_deref().and_then(&read);
                if sender.send((index, bytes)).is_err() {
                    return;
                }
            }
        });
    if let Err(error) = reading {
        log::failure("engine.attachment_read_failed", &error);
    }
    loop {
        match receiver.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok((index, bytes)) => contents[index] = bytes,
            Err(mpsc::RecvTimeoutError::Disconnected) => return contents,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let late = std::io::Error::from(std::io::ErrorKind::TimedOut);
                log::failure("engine.attachment_read_failed", &late);
                return contents;
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_the_disk_does_not_give_is_linked_and_the_others_are_read() {
        let (_disk, stuck) = mpsc::channel::<()>();
        let stuck = Mutex::new(stuck);
        let wanted = vec![None, Some("stuck".to_owned()), Some("behind it".to_owned())];
        let read = move |path: &str| {
            if path == "stuck" {
                // Bounded, so that a read somebody waits for fails this test and does not hang it.
                let limit = Duration::from_secs(10);
                stuck.lock().unwrap().recv_timeout(limit).ok();
            }
            Some(path.as_bytes().to_vec())
        };
        let contents = read_in_time(wanted, Duration::from_millis(50), read);
        assert_eq!(contents, [None, None, None]);

        let wanted = vec![None, Some("one".to_owned()), Some("two".to_owned())];
        let read = |path: &str| Some(path.as_bytes().to_vec());
        let contents = read_in_time(wanted, Duration::from_secs(60), read);
        assert_eq!(
            contents,
            [None, Some(b"one".to_vec()), Some(b"two".to_vec())]
        );
    }
}
