//! When a language server runs at all (ADR 0042): only while an open editor or unfinished work
//! needs its process. One rule, evaluated wherever that can change:
//!
//! - a new link to the supervisor (reconcile), and a server that exited (restart): after a
//!   restart of the engine nothing is warm, so an idle server is parked at once;
//! - a write confirmed, a request answered, an editor opened or closed, a rename that changes a
//!   file's language: a running server nothing needs is parked once it has stayed so for the
//!   grace (`limits::LSP_IDLE_GRACE_MS`), by the tick;
//! - a workspace closed: its servers stop at once;
//! - a change of the folder's trust: the old process is closed at once (`trust.rs`), and a new
//!   one starts only if something needs it.
//!
//! A request with no answer yet keeps a server only while its file is open: closing the file, or
//! a failure of the server, ends the request.

use super::{
    incoming::DiagnosticUpdate,
    runtime::{language, language_mut},
    state::{Query, Server},
};
use crate::{
    core::Core,
    errors::{self, Result},
    model::RunningPane,
};
use soyeht_store::editor::EditorFile;
use std::{collections::BTreeMap, path::Path};

pub(super) fn in_open_pane(file: &EditorFile, panes: &BTreeMap<String, RunningPane>) -> bool {
    file.pane_id
        .as_ref()
        .is_some_and(|pane_id| panes.get(pane_id).is_some_and(|pane| !pane.stored.closed))
}

/// The files an editor pane has open.
pub(super) fn open_editor_files(core: &Core) -> impl Iterator<Item = &EditorFile> {
    core.editor
        .open_files()
        .filter(|file| in_open_pane(file, &core.panes))
}

pub(super) fn is_open(core: &Core, file_id: &str) -> bool {
    open_editor_files(core).any(|file| file.file_id == file_id)
}

/// Whether `server` has a reason to run: unfinished work, or an open editor on a file of its
/// workspace and language (which it may not have been sent yet).
fn needed(core: &Core, server: &Server) -> bool {
    server.has_pending_work() || serves_open_file(core, server)
}

fn serves_open_file(core: &Core, server: &Server) -> bool {
    open_editor_files(core)
        .any(|file| file.workspace_id == server.workspace_id && file.language == server.language)
}

pub(super) fn requires_process(core: &Core, key: &str) -> Result<bool> {
    Ok(needed(core, language(&core.languages, key)?))
}

/// When an idle server is to be parked, by the engine's clock.
pub(super) fn due_ms(core: &Core, server: &Server) -> Option<i64> {
    server
        .idle_since_ms
        .map(|since| since.saturating_add(core.hooks.language_idle_grace_ms()))
}

/// Parks the server `key` at once if nothing needs it, and says whether it did. `process` is the
/// one the supervisor holds for it.
pub(super) fn park_if_idle(core: &mut Core, key: &str, process: Option<String>) -> Result<bool> {
    if requires_process(core, key)? {
        return Ok(false);
    }
    park(core, key, process)?;
    Ok(true)
}

/// Ends the server's process, if it has one, and leaves it to start again when something needs
/// it.
pub(super) fn park(core: &mut Core, key: &str, process: Option<String>) -> Result<()> {
    if process.is_none() && language(&core.languages, key)?.instance_id.is_none() {
        core.forget_reads(&crate::read_ahead::language(key));
        return Ok(());
    }
    stop(core, key, process)
}

/// Ends the server's process and whatever start of one is on its way.
fn stop(core: &mut Core, key: &str, process: Option<String>) -> Result<()> {
    if let Some(instance_id) = &process {
        core.close_process(instance_id);
    }
    core.forget_reads(&crate::read_ahead::language(key));
    core.languages.retries.forget(key);
    let dropped = language_mut(&mut core.languages, key)?.drop_unanswered(|_| true);
    let failed = core.fail_language_contexts(
        &dropped,
        errors::harness_unavailable("The language server stopped"),
    );
    errors::log_if_failed("engine.lsp_fail_waiters_failed", failed);
    let server = language_mut(&mut core.languages, key)?;
    let unconfirmed = server.receipts();
    server.restart("No open editor pane requires this language server")?;
    core.persist_language_server(key, Vec::new())?;
    core.confirm_language_writes(unconfirmed);
    Ok(())
}

/// Looks again at a running server after something that can change whether it is needed: one
/// nothing needs keeps the time it was first found so, and one needed again loses it.
pub(super) fn release_idle(core: &mut Core, key: &str) {
    let now = core.now_ms();
    let Some(server) = core.languages.get(key) else {
        return;
    };
    // A server with no process has nothing to release; a start on its way is looked at again
    // when its first write is confirmed.
    let idle = server.instance_id.is_some() && !needed(core, server);
    if let Some(server) = core.languages.get_mut(key) {
        server.idle_since_ms = idle.then(|| server.idle_since_ms.unwrap_or(now));
    }
}

/// The same for every server.
pub(crate) fn release_all_idle(core: &mut Core) {
    for key in core.languages.keys() {
        release_idle(core, &key);
    }
}

/// Parks the server `key` if its grace has ended and still nothing needs it.
pub(super) fn park_when_due(core: &mut Core, key: &str) {
    let Some(server) = core.languages.get(key) else {
        return;
    };
    if due_ms(core, server).is_none_or(|due| core.now_ms() < due) {
        return;
    }
    let held = server.instance_id.clone();
    match park_if_idle(core, key, held) {
        Ok(true) => {}
        Ok(false) => release_idle(core, key),
        Err(error) => errors::log_if_failed("engine.lsp_park_failed", Err(error)),
    }
}

/// Drops the requests of `key` with no answer that `unwanted` picks, and returns their contexts.
fn drop_requests(core: &mut Core, key: &str, unwanted: impl Fn(&Query) -> bool) -> Vec<String> {
    let dropped = core
        .languages
        .get_mut(key)
        .map(|server| server.drop_unanswered(unwanted))
        .unwrap_or_default();
    if !dropped.is_empty() {
        let stored = core.persist_language_server(key, Vec::new());
        errors::log_if_failed("engine.lsp_drop_requests_failed", stored);
    }
    dropped
}

/// The files `file_ids` are no longer open where their servers knew them: the requests still
/// waiting about them end, a server that other files need closes their documents, and one nothing
/// else needs starts its grace. That one is not written to, which would keep it: a document opened
/// there again within the grace is closed first.
pub(crate) fn files_left(core: &mut Core, file_ids: &[String]) {
    for key in core.languages.keys() {
        let mut forgot = false;
        if let Some(server) = core.languages.get_mut(&key) {
            for file_id in file_ids {
                forgot |= server.forget_diagnostics(file_id);
            }
        }
        let dropped = drop_requests(core, &key, |query| file_ids.contains(&query.file_id));
        let failed = core.fail_language_contexts(
            &dropped,
            errors::not_found("The file is no longer open in the editor"),
        );
        errors::log_if_failed("engine.lsp_fail_waiters_failed", failed);
        let (closing, shown) = left_documents(core, &key, file_ids);
        let persisted = !dropped.is_empty() || !closing.is_empty();
        for uri in closing {
            let closed = core.close_language_document(&key, &uri);
            errors::log_if_failed("engine.lsp_close_document_failed", closed);
        }
        for file in shown {
            let told = core.sync_language_document(&key, &file);
            errors::log_if_failed("engine.lsp_open_document_failed", told);
        }
        if forgot && !persisted {
            let stored = core.persist_language_server(&key, Vec::new());
            errors::log_if_failed("engine.lsp_forget_diagnostics_failed", stored);
        }
    }
    release_all_idle(core);
}

/// Closes any document the server still holds for a file that is no longer open, other than
/// `keep`.
pub(super) fn close_stale_documents(core: &mut Core, key: &str, keep: &str) -> Result<()> {
    let closing: Vec<_> = language(&core.languages, key)?
        .documents
        .iter()
        .filter(|(_, doc)| doc.file_id != keep && !is_open(core, &doc.file_id))
        .map(|(uri, _)| uri.clone())
        .collect();
    for uri in closing {
        core.close_language_document(key, &uri)?;
    }
    Ok(())
}

/// Of the documents of `file_ids` in a server that another open file uses: those no open pane
/// shows, and the files of the panes that still show the others.
fn left_documents(core: &Core, key: &str, file_ids: &[String]) -> (Vec<String>, Vec<EditorFile>) {
    let (mut closing, mut shown) = (Vec::new(), Vec::new());
    let Some(server) = core
        .languages
        .get(key)
        .filter(|server| serves_open_file(core, server))
    else {
        return (closing, shown);
    };
    for (uri, document) in &server.documents {
        if !file_ids.contains(&document.file_id) {
            continue;
        }
        let other = open_editor_files(core).find(|file| {
            file.workspace_id == server.workspace_id
                && file.language == server.language
                && super::runtime::file_uri(Path::new(&server.root), &file.relative_path)
                    .is_ok_and(|open_uri| open_uri == *uri)
        });
        match other {
            Some(file) => shown.push(file.clone()),
            None => closing.push(uri.clone()),
        }
    }
    (closing, shown)
}

/// Takes what a server wrote. What it says of a file that closed while the server waits out its
/// grace is dropped.
pub(super) fn accept_output(
    core: &mut Core,
    key: &str,
    bytes: &[u8],
) -> Result<Vec<DiagnosticUpdate>> {
    let updates = language_mut(&mut core.languages, key)?.accept(bytes)?;
    let (open, closed): (Vec<_>, Vec<_>) = updates
        .into_iter()
        .partition(|update| is_open(core, &update.file_id));
    let server = language_mut(&mut core.languages, key)?;
    for update in closed {
        server.forget_diagnostics(&update.file_id);
    }
    Ok(open)
}

/// The files the editor holds for the pane `pane_id`: what a close of the pane leaves behind.
pub(crate) fn pane_files(core: &Core, pane_id: &str) -> Vec<String> {
    core.editor
        .open_files()
        .filter(|file| file.pane_id.as_deref() == Some(pane_id))
        .map(|file| file.file_id.clone())
        .collect()
}

/// A closed workspace has nothing to come back to: its servers stop at once.
pub(crate) fn workspace_closed(core: &mut Core, workspace_id: &str) {
    for key in core.languages.keys() {
        let Some(server) = core.languages.get(&key) else {
            continue;
        };
        if server.workspace_id != workspace_id {
            continue;
        }
        let held = server.instance_id.clone();
        errors::log_if_failed("engine.lsp_park_failed", stop(core, &key, held));
    }
}
