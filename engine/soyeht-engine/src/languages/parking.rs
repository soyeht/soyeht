//! When a language server runs at all (ADR 0042): only while an open editor or unfinished work
//! needs its process. One rule, evaluated wherever that can stop being true: a new link to the
//! supervisor, a write confirmed, a request answered, an editor closed.

use super::runtime::{language, language_mut};
use crate::{
    core::Core,
    errors::{self, Result},
    model::RunningPane,
};
use soyeht_store::editor::EditorFile;
use std::collections::BTreeMap;

pub(super) fn in_open_pane(file: &EditorFile, panes: &BTreeMap<String, RunningPane>) -> bool {
    file.pane_id
        .as_ref()
        .is_some_and(|pane_id| panes.get(pane_id).is_some_and(|pane| !pane.stored.closed))
}

/// Whether the server `key` has a reason to run: unfinished work, or an open editor on a file of
/// its workspace and language (which it may not have been sent yet).
pub(super) fn requires_process(core: &Core, key: &str) -> Result<bool> {
    let server = language(&core.languages, key)?;
    Ok(server.has_pending_work()
        || core.editor.open_files().any(|file| {
            file.workspace_id == server.workspace_id
                && file.language == server.language
                && in_open_pane(file, &core.panes)
        }))
}

/// Parks the server `key` if nothing needs it, and says whether it did. `process` is the one the
/// supervisor holds for it.
pub(super) fn park_if_idle(core: &mut Core, key: &str, process: Option<String>) -> Result<bool> {
    if requires_process(core, key)? {
        return Ok(false);
    }
    park(core, key, process)?;
    Ok(true)
}

/// Ends the server's process and leaves it to start again when something needs it.
pub(super) fn park(core: &mut Core, key: &str, process: Option<String>) -> Result<()> {
    if let Some(instance_id) = &process {
        core.close_process(instance_id);
    }
    core.forget_reads(&crate::read_ahead::language(key));
    let server = language(&core.languages, key)?;
    if process.is_none() && server.instance_id.is_none() {
        return Ok(());
    }
    let unconfirmed = server.pending_writes.keys().cloned().collect();
    language_mut(&mut core.languages, key)?
        .restart("No open editor pane requires this language server")?;
    core.persist_language_server(key, Vec::new())?;
    core.confirm_language_writes(unconfirmed);
    Ok(())
}

/// The rule for a server of a running engine, after work of it ended. A failure is logged: the
/// work that ended is done either way.
pub(super) fn release_idle(core: &mut Core, key: &str) {
    let held = core
        .languages
        .get(key)
        .and_then(|server| server.instance_id.clone());
    // A server with no process has nothing to release; a start on its way is looked at again
    // when its first write is confirmed.
    if held.is_some() {
        let parked = park_if_idle(core, key, held);
        errors::log_if_failed("engine.lsp_park_failed", parked.map(drop));
    }
}

/// The same for every server, after an editor closed.
pub(crate) fn release_all_idle(core: &mut Core) {
    for key in core.languages.keys() {
        release_idle(core, &key);
    }
}
