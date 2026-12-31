//! `project.entry.create`, `project.entry.rename` and `project.entry.delete`.
//!
//! The filesystem change happens first, confined to the workspace by
//! `ProjectRoot`; the mutation that follows records the result and moves or
//! closes the editor files that lived at the old path. A rename keeps every
//! open buffer, draft and local history attached to its file. A delete saves
//! pending drafts first, refuses while a draft conflicts with the disk, and
//! closes the tabs of what it removed. The saves are disk jobs the request waits for off the
//! Core lock, and so is the delete itself (`project_delete.rs`).

use super::{
    disk_effects::SETTLE_WAIT,
    persistence::parameters,
    project_delete::{self, ProjectDelete},
    project_paths::normalized,
    project_tree::project_error,
};
use crate::{
    caller::Caller,
    core::{Core, persist_pane},
    dispatch::Outcome,
    errors::{self, Result},
    job_answer::WAIT_SLACK,
    model,
    offload::Offload,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    EditorSaveFailure, PaneMode, ProjectDeleteOutcome, ProjectEntryCreateParams,
    ProjectEntryCreateResult, ProjectEntryDeleteParams, ProjectEntryDeleteResult,
    ProjectEntryRenameParams, ProjectEntryRenameResult, event, method,
};
use soyeht_store::editor::{EditorFile, document};
use std::{collections::BTreeMap, path::Path, time::Instant};

/// What the earlier passes of one request have settled (see `project_entry_request`).
pub(crate) struct Settling {
    passes: u8,
    /// The pending drafts the delete began with, and their revisions.
    drafts: BTreeMap<String, u64>,
}

/// How many times a request waits for the disk: a rename waits for the jobs that were running; a
/// delete also waits for the saves it started once those ended.
const RENAME_WAITS: u8 = 1;
const DELETE_WAITS: u8 = 2;

impl Core {
    /// A rename or a delete. When a disk job is working on a file it moves or removes, the
    /// request waits for that job off the Core lock (ADR 0097), then runs again under the lock:
    /// a write that is renaming its temporary file over the old path would recreate the file
    /// after it moved. A delete also starts the save of every pending draft under the path; a job
    /// that was running (a disk check) keeps a save from starting, so the delete starts it again
    /// once that job ended, for the drafts that have not changed and whose save has not failed,
    /// and waits again. A disk that does not answer in time refuses the request as
    /// `stale_version`, and so does a pass after the last one that finds another job started.
    pub(crate) fn project_entry_request(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        earlier: Option<Settling>,
    ) -> Result<Outcome> {
        let (workspace_id, path, destination) = self.project_entry_target(method, params)?;
        let deleting = method == method::PROJECT_ENTRY_DELETE;
        if deleting {
            // The same request may have started the delete, or ended it, since this one was read.
            if let Some(result) = self.repeated_mutation(connection, method, params)? {
                return Ok(Outcome::Reply(result));
            }
            let caller = Caller::of(self, connection, method, params)?;
            if let Some(joined) = project_delete::join(self, &caller)? {
                return Ok(joined);
            }
        }
        project_delete::refuse_while_deleting(self, &workspace_id, &path)?;
        if let Some(to) = &destination {
            project_delete::refuse_while_deleting(self, &workspace_id, to)?;
        }
        let passes = earlier.as_ref().map_or(0, |earlier| earlier.passes);
        let mut drafts = earlier.map(|earlier| earlier.drafts).unwrap_or_default();
        if deleting {
            self.start_saves_before_delete(&workspace_id, &path, passes == 0, &mut drafts)?;
        }
        let mut signals = self.disk_job_signals_under(&workspace_id, &path)?;
        if let Some(to) = &destination {
            signals.extend(self.disk_job_signals_under(&workspace_id, to)?);
        }
        if signals.is_empty() {
            return if deleting {
                self.project_entry_delete(connection, params)
            } else {
                self.project_entry_rename(connection, params)
                    .map(Outcome::Reply)
            };
        }
        if passes >= if deleting { DELETE_WAITS } else { RENAME_WAITS } {
            return Err(errors::stale_version("The file is being saved"));
        }
        let (connection, method, params) =
            (connection.to_owned(), method.to_owned(), params.clone());
        let settling = Settling {
            passes: passes + 1,
            drafts,
        };
        // The requests behind this one on the connection wait too: a delete has not taken its place yet,
        // so nothing would refuse the ones it clashes with.
        Ok(Outcome::Offload(Offload::new(
            "The file is still being saved",
            SETTLE_WAIT + WAIT_SLACK,
            move || {
                let deadline = Instant::now() + SETTLE_WAIT;
                Ok(signals
                    .iter()
                    .all(|signal| signal.wait(deadline.saturating_duration_since(Instant::now()))))
            },
            move |core, ended| {
                if !matches!(ended, Ok(true)) {
                    return Err(errors::stale_version("The file is being saved"));
                }
                core.apply_background();
                core.project_entry_request(&connection, &method, &params, Some(settling))
            },
        )))
    }

    /// Starts the save of each pending draft under `path`. The first pass takes the drafts there
    /// are; a later one saves again only those the person has not typed in since and whose save
    /// has not failed, which a job that was running kept from starting.
    fn start_saves_before_delete(
        &mut self,
        workspace_id: &str,
        path: &str,
        first: bool,
        drafts: &mut BTreeMap<String, u64>,
    ) -> Result<()> {
        if first {
            for file in self.live_files_under(workspace_id, path)? {
                if file.draft_text.is_some() && file.conflict_text.is_none() {
                    drafts.insert(file.file_id, file.revision);
                }
            }
        }
        for (file_id, revision) in drafts.iter() {
            let unchanged = self
                .editor
                .stored(file_id)
                .is_ok_and(|file| file.revision == *revision);
            if unchanged && (first || self.editor.save_failure(file_id).is_none()) {
                self.start_pending_save(file_id);
            }
        }
        Ok(())
    }

    pub fn project_entry_create(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: ProjectEntryCreateParams = parameters(params, "project entry create")?;
        let path = normalized(&request.path).map_err(project_error)?;
        project_delete::refuse_while_deleting(self, &request.workspace_id, &path)?;
        let entry = self
            .project_root(&request.workspace_id)?
            .create(&request.path, request.kind)
            .map_err(project_error)?;
        let result = serde_json::to_value(ProjectEntryCreateResult {
            workspace_id: request.workspace_id,
            entry,
        })
        .map_err(|_| errors::internal("Project entry serialization failed"))?;
        Ok(self
            .mutate(connection, method::PROJECT_ENTRY_CREATE, params, |_| {
                Ok((result, Vec::new()))
            })?
            .result)
    }

    pub fn project_entry_rename(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: ProjectEntryRenameParams = parameters(params, "project entry rename")?;
        let from = self.resolve_entry_path(&request.workspace_id, &request.from)?;
        let to = self.resolve_entry_path(&request.workspace_id, &request.to)?;
        let root = self.project_root(&request.workspace_id)?;
        if from == to {
            root.entry(&from).map_err(project_error)?;
            let result = serde_json::to_value(ProjectEntryRenameResult {
                workspace_id: request.workspace_id,
                from,
                to,
                files: Vec::new(),
            })
            .map_err(|_| errors::internal("Project rename serialization failed"))?;
            return Ok(self
                .mutate(connection, method::PROJECT_ENTRY_RENAME, params, |_| {
                    Ok((result, Vec::new()))
                })?
                .result);
        }
        project_delete::refuse_while_deleting(self, &request.workspace_id, &to)?;
        if !self
            .live_files_under(&request.workspace_id, &to)?
            .is_empty()
        {
            return Err(errors::invalid(
                "An open editor still owns the destination path",
            ));
        }
        let moving = self.live_files_under(&request.workspace_id, &from)?;
        self.refuse_open_writing(&moving)?;
        // `project_entry_request` waited for the jobs; one that started since is refused.
        self.refuse_while_saving(&request.workspace_id, &from)?;
        self.refuse_while_saving(&request.workspace_id, &to)?;
        root.rename(&from, &to).map_err(project_error)?;
        match self.record_rename(
            connection,
            params,
            &request.workspace_id,
            &from,
            &to,
            moving,
        ) {
            Ok(result) => Ok(result),
            Err(error) => match root.rename(&to, &from).map_err(project_error) {
                Ok(()) => Err(error),
                Err(rollback) => Err(errors::internal(format!(
                    "Moved {from} to {to} on disk, but updating editor state failed ({error}) and moving it back failed ({rollback})"
                ))),
            },
        }
    }

    fn record_rename(
        &mut self,
        connection: &str,
        params: &Value,
        workspace_id: &str,
        from: &str,
        to: &str,
        moving: Vec<EditorFile>,
    ) -> Result<Value> {
        let now = self.now_ms();
        let mut files = Vec::new();
        let mut panes = Vec::new();
        for file in moving {
            let Ok(mut moved) = self.editor.stored(&file.file_id).cloned() else {
                continue;
            };
            moved.relative_path = format!("{to}{}", &file.relative_path[from.len()..]);
            moved.language = super::language(Path::new(&moved.relative_path));
            moved.updated_ms = now;
            if let Some(pane) = moved
                .pane_id
                .as_deref()
                .and_then(|pane_id| self.panes.get(pane_id))
                .map(|running| running.stored.clone())
                .filter(|_| file.relative_path == from)
            {
                panes.push(renamed_pane(
                    pane,
                    &file.relative_path,
                    &moved.relative_path,
                ));
            }
            files.push(moved);
        }
        let documents = files
            .iter()
            .map(document)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(errors::storage)?;
        let result = serde_json::to_value(ProjectEntryRenameResult {
            workspace_id: workspace_id.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
            files: documents,
        })
        .map_err(|_| errors::internal("Project rename serialization failed"))?;
        let workspace_id = workspace_id.to_owned();
        let from = from.to_owned();
        let to = to.to_owned();
        let mutation = self.mutate(connection, method::PROJECT_ENTRY_RENAME, params, |change| {
            change.move_editor_paths(&workspace_id, &from, &to)?;
            let mut events = Vec::new();
            for file in &files {
                change.save_editor_file(file)?;
            }
            for pane in &panes {
                persist_pane(change, pane)?;
                events.push((event::PANE_RENAMED.into(), json!({"pane":pane.pane})));
            }
            events.push((event::PROJECT_ENTRY_RENAMED.into(), result.clone()));
            events.push(super::tabs::refresh_tabs(change, &workspace_id)?);
            Ok((result, events))
        })?;
        if !mutation.repeated {
            let mut moved_ids = Vec::with_capacity(files.len());
            for file in &files {
                moved_ids.push(file.file_id.clone());
                self.editor.replace(file.clone(), now);
            }
            // Close old URIs and fail requests waiting on the old path before opening the new ones.
            crate::languages::parking::files_left(self, &moved_ids);
            for file in &files {
                self.track_language_file(file);
            }
            for pane in panes {
                if let Some(running) = self.panes.get_mut(&pane.pane.pane_id) {
                    running.stored = pane;
                }
            }
        }
        Ok(mutation.result)
    }

    fn project_entry_delete(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let request: ProjectEntryDeleteParams = parameters(params, "project entry delete")?;
        let path = self.resolve_entry_path(&request.workspace_id, &request.path)?;
        let open = self.live_files_under(&request.workspace_id, &path)?;
        self.refuse_open_writing(&open)?;
        self.refuse_while_saving(&request.workspace_id, &path)?;
        // `project_entry_request` started the saves and waited for them: a draft that is still
        // there was not saved (a conflict, or a disk that refused).
        let open_draft = open.iter().find(|file| {
            self.editor
                .stored(&file.file_id)
                .is_ok_and(|current| current.draft_text.is_some())
        });
        let closed_draft = if open_draft.is_some() {
            None
        } else {
            self.store
                .editor_draft_under(&request.workspace_id, &path)
                .map_err(errors::storage)?
        };
        if let Some(file) = open_draft.or(closed_draft.as_ref()) {
            let why = self
                .editor
                .save_failure(&file.file_id)
                .map_or(String::new(), |failure| {
                    format!(
                        " and could not be saved ({})",
                        save_failure_reason(&failure)
                    )
                });
            let action = if open_draft.is_some() {
                "resolve them"
            } else {
                "open it and resolve them"
            };
            return Err(errors::invalid(format!(
                "{} has unsaved changes{why}; {action} before deleting",
                file.relative_path
            )));
        }
        let caller = Caller::of(self, connection, method::PROJECT_ENTRY_DELETE, params)?;
        project_delete::start(self, caller, request, path)
    }

    /// Records a delete that has ended on the disk, and closes the tabs of what it removed. A tab
    /// with text typed since the delete began stays, with its text, as for a file another program
    /// deletes; so does a file opened as a writing document since.
    pub(super) fn record_delete(
        &mut self,
        deletion: &ProjectDelete,
        outcome: ProjectDeleteOutcome,
    ) -> Result<Value> {
        let workspace_id = deletion.workspace_id.as_str();
        let result = serde_json::to_value(ProjectEntryDeleteResult {
            workspace_id: workspace_id.to_owned(),
            path: deletion.path.clone(),
            outcome: outcome.clone(),
        })
        .map_err(|_| errors::internal("Project delete serialization failed"))?;
        if outcome == ProjectDeleteOutcome::NeedsConfirmation {
            let mutation = deletion.caller.mutate(self, |_| Ok((result, Vec::new())))?;
            return Ok(mutation.result);
        }
        let mut workspace = match model::workspace(&self.store, workspace_id) {
            Ok(workspace) => workspace,
            // The workspace closed while the delete ran; record the result and receipt only.
            Err(errors::Error::NotFound(_)) => {
                let mutation = deletion.caller.mutate(self, |_| Ok((result, Vec::new())))?;
                return Ok(mutation.result);
            }
            Err(error) => return Err(error),
        };
        let mut open = self.live_files_under(workspace_id, &deletion.path)?;
        open.retain(|file| {
            let drafted = self
                .editor
                .stored(&file.file_id)
                .is_ok_and(|current| current.draft_text.is_some());
            !drafted && self.refuse_open_writing(std::slice::from_ref(file)).is_ok()
        });
        let closing_ids: Vec<&str> = open
            .iter()
            .filter_map(|file| file.pane_id.as_deref())
            .filter(|pane_id| self.panes.get(*pane_id).is_some_and(|p| !p.stored.closed))
            .collect();
        let other_editors = self.remaining_editor_panes(workspace_id, &closing_ids);
        let mut layout_changed = false;
        let mut closing = Vec::new();
        let mut events = Vec::new();
        for pane_id in closing_ids {
            let Some(running) = self.panes.get(pane_id).filter(|pane| !pane.stored.closed) else {
                continue;
            };
            let mut saved = running.stored.clone();
            saved.closed = true;
            if let Some(layout) =
                crate::workspace_layout::closing_pane(&workspace.layout, pane_id, &other_editors)
            {
                workspace.layout = layout;
                layout_changed = true;
            }
            events.push(model::pane_closed(pane_id, workspace_id)?);
            closing.push(saved);
        }
        if layout_changed {
            events.push((
                event::WORKSPACE_LAYOUT_UPDATED.into(),
                json!({"workspace":workspace}),
            ));
        }
        let mutation = deletion.caller.mutate(self, |change| {
            for saved in &closing {
                persist_pane(change, saved)?;
            }
            if layout_changed {
                change.update_workspace(&workspace)?;
            }
            events.push(super::tabs::refresh_tabs(change, workspace_id)?);
            Ok((result, events))
        })?;
        if !mutation.repeated {
            for saved in closing {
                let id = saved.pane.pane_id.clone();
                if let Some(running) = self.panes.get_mut(&id) {
                    running.stored = saved;
                }
                self.finish_close(&id)?;
            }
        }
        Ok(mutation.result)
    }

    /// Writing documents keep sidecar state next to their file; they move and
    /// close through the writing surface, never under it.
    fn refuse_open_writing(&self, files: &[EditorFile]) -> Result<()> {
        let writing = files.iter().find(|file| {
            file.pane_id
                .as_deref()
                .and_then(|pane_id| self.panes.get(pane_id))
                .is_some_and(|pane| pane.stored.pane.mode == PaneMode::Writing)
        });
        match writing {
            Some(file) => Err(errors::invalid(format!(
                "{} is open as a writing document; close it first",
                file.relative_path
            ))),
            None => Ok(()),
        }
    }

    /// Editor files with a live pane at `path` or below it.
    fn live_files_under(&self, workspace_id: &str, path: &str) -> Result<Vec<EditorFile>> {
        let prefix = format!("{path}/");
        Ok(self
            .store
            .editor_files()
            .map_err(errors::storage)?
            .into_iter()
            .filter(|file| {
                file.workspace_id == workspace_id
                    && (file.relative_path == path || file.relative_path.starts_with(&prefix))
            })
            .collect())
    }

    /// Resolves `path` with its parent folder canonicalized and its final name
    /// kept, so open files reached through a symlinked folder are found.
    fn resolve_entry_path(&self, workspace_id: &str, path: &str) -> Result<String> {
        let path = normalized(path).map_err(project_error)?;
        self.project_root(workspace_id)?
            .canonical_parent_relative(&path)
            .map_err(project_error)
    }

    /// The workspace and the resolved path(s) a rename or a delete acts on.
    fn project_entry_target(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<(String, String, Option<String>)> {
        if method == method::PROJECT_ENTRY_RENAME {
            let request: ProjectEntryRenameParams = parameters(params, "project entry rename")?;
            let from = self.resolve_entry_path(&request.workspace_id, &request.from)?;
            let to = self.resolve_entry_path(&request.workspace_id, &request.to)?;
            let destination = (to != from).then_some(to);
            return Ok((request.workspace_id, from, destination));
        }
        let request: ProjectEntryDeleteParams = parameters(params, "project entry delete")?;
        let path = self.resolve_entry_path(&request.workspace_id, &request.path)?;
        Ok((request.workspace_id, path, None))
    }
}

/// What a client is told about a save that failed.
pub(super) fn save_failure_reason(failure: &EditorSaveFailure) -> &'static str {
    match failure {
        EditorSaveFailure::Missing => "the file is gone",
        EditorSaveFailure::Denied => "permission was denied",
        EditorSaveFailure::Full => "the disk is full",
        EditorSaveFailure::Other => "the disk refused it",
    }
}

/// A pane named after its file follows the rename; a name the person chose stays.
fn renamed_pane(mut pane: model::StoredPane, old_path: &str, new_path: &str) -> model::StoredPane {
    let file_name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    if pane.pane.name == file_name(old_path) {
        pane.pane.name = file_name(new_path);
        pane.pane.phrase = format!("Editing {}", pane.pane.name);
    }
    pane
}
