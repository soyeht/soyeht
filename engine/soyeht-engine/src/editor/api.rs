use super::{
    Service,
    persistence::{filesystem_author, next_revision, outside_version, stored_version},
    service::ResolvedPath,
    tabs::EditorPaneOpening,
};
use crate::{
    core::Core,
    errors::{self, Result},
    model::{self, StoredPane},
};
use serde_json::{Value, json};
use soyeht_protocol::{
    EditorContentSource, FileOpenParams, FileOpenResult, FileReadParams, FileReadResult,
    FileSaveParams, FileSaveResult, Pane, PaneMode, method, shared_text::SharedText,
};
use soyeht_store::editor::{EditorFile, StoredFileVersion, document};
use std::path::Path;
use uuid::Uuid;

pub(crate) const INITIAL_VIEWPORT_LINES: usize = 200;

struct ReattachRequest<'a> {
    connection: &'a str,
    method: &'a str,
    params: &'a Value,
    line: Option<u32>,
    column: Option<u32>,
    pane_only: bool,
    preview: bool,
    workspace: &'a soyeht_protocol::Workspace,
    canonical: &'a Path,
}

impl Core {
    pub fn file_open(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: FileOpenParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid file open parameters"))?;
        self.open_editor(connection, method::FILE_OPEN, params, request, false)
    }

    /// The editor pane of `workspace` that `params` asks for, as the reply of `method`, the request
    /// that made it.
    pub fn editor_pane_create(
        &mut self,
        connection: &str,
        (method, params): (&str, &Value),
        workspace: &str,
    ) -> Result<Value> {
        let request = FileOpenParams {
            workspace_id: workspace.into(),
            path: errors::param_str(params, "path")?.into(),
            line: None,
            column: None,
            preview: None,
            idempotency_key: errors::param_str(params, "idempotencyKey")?.into(),
        };
        self.open_editor(connection, method, params, request, true)
    }

    fn open_editor(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        request: FileOpenParams,
        pane_only: bool,
    ) -> Result<Value> {
        let workspace = crate::model::workspace(&self.store, &request.workspace_id)?;
        let resolved = resolve_named(&self.editor, Path::new(&workspace.path), &request.path)?;
        if let Some(file) = self
            .store
            .editor_file_for_path(&request.workspace_id, &resolved.relative)
            .map_err(errors::storage)?
        {
            if file.pane_id.as_deref().is_some_and(|pane_id| {
                self.panes
                    .get(pane_id)
                    .is_some_and(|pane| !pane.stored.closed)
            }) {
                let result = self.open_result(&file, request.line, request.column)?;
                let reply = open_reply(result, pane_only)?;
                let pane_id = file.pane_id.clone().unwrap_or_default();
                let pin = request.preview != Some(true);
                return Ok(self
                    .mutate(connection, method, params, |change| {
                        let events = if pin {
                            super::tabs::pin_tab(change, &request.workspace_id, &pane_id)?
                                .into_iter()
                                .collect()
                        } else {
                            Vec::new()
                        };
                        Ok((reply, events))
                    })?
                    .result);
            }
            return self.reattach_editor(
                ReattachRequest {
                    connection,
                    method,
                    params,
                    line: request.line,
                    column: request.column,
                    pane_only,
                    preview: request.preview == Some(true),
                    workspace: &workspace,
                    canonical: &resolved.canonical,
                },
                file,
            );
        }
        let text = self.editor.read_disk(&resolved.canonical)?;
        let language = super::language(&resolved.canonical);
        let pane = editor_pane(&workspace, &resolved.relative);
        let saved = StoredPane {
            pane: pane.clone(),
            closed: false,
            instance_key: Uuid::new_v4().to_string(),
            instance_id: None,
            supervisor_id: None,
            sequence_base: 0,
        };
        let file = EditorFile {
            file_id: Uuid::new_v4().to_string(),
            pane_id: Some(pane.pane_id.clone()),
            workspace_id: workspace.workspace_id,
            relative_path: resolved.relative,
            language,
            revision: 1,
            disk_revision: 1,
            disk_text: text,
            draft_text: None,
            draft_author: None,
            conflict_text: None,
            watching: true,
            updated_ms: self.now_ms(),
        };
        let (opened, syntax) = initial_open_result(&file, &pane, request.line, request.column)?;
        self.commit_editor_pane(EditorPaneOpening {
            connection,
            method,
            params,
            created_event: pane_created_event(&saved.pane, &opened.file, None)?,
            reply: open_reply(opened, pane_only)?,
            saved,
            file,
            syntax,
            versions: Vec::new(),
            preview: request.preview == Some(true),
        })
    }

    fn reattach_editor(&mut self, request: ReattachRequest<'_>, file: EditorFile) -> Result<Value> {
        let disk = self.editor.read_disk(request.canonical)?;
        let (mut file, versions) =
            reconcile_reopened_file(file, disk, self.now_ms(), self.timestamp())?;
        let pane = editor_pane(request.workspace, &file.relative_path);
        file.pane_id = Some(pane.pane_id.clone());
        file.watching = true;
        file.language = super::language(request.canonical);
        let pending_draft = file.draft_text.is_some() && file.conflict_text.is_none();
        let file_id = file.file_id.clone();
        let saved = StoredPane {
            pane: pane.clone(),
            closed: false,
            instance_key: Uuid::new_v4().to_string(),
            instance_id: None,
            supervisor_id: None,
            sequence_base: 0,
        };
        let (opened, syntax) = initial_open_result(&file, &pane, request.line, request.column)?;
        let result = self.commit_editor_pane(EditorPaneOpening {
            connection: request.connection,
            method: request.method,
            params: request.params,
            created_event: pane_created_event(&saved.pane, &opened.file, None)?,
            reply: open_reply(opened, request.pane_only)?,
            saved,
            file,
            syntax,
            versions,
            preview: request.preview,
        })?;
        if pending_draft {
            // A draft left behind by a closed tab resumes its pending autosave.
            self.editor.defer_save(&file_id, self.now_ms());
        }
        Ok(result)
    }

    pub fn file_read(&mut self, params: &Value) -> Result<Value> {
        let request: FileReadParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid file read parameters"))?;
        let file = self.editor.stored(&request.file_id)?;
        if request
            .revision
            .as_deref()
            .is_some_and(|revision| revision.parse::<u64>().ok() != Some(file.revision))
        {
            return Err(errors::stale_version("File revision changed"));
        }
        let buffer = request.version_id.is_none()
            && request
                .source
                .as_ref()
                .is_none_or(|source| *source == EditorContentSource::Buffer);
        let (source, lines) = if buffer {
            // The common read: the lines come from the text the editor holds, not from a copy.
            let lines = self.editor.viewport_of_buffer(
                &request.file_id,
                request.from_line as usize,
                request.line_count as usize,
            )?;
            (EditorContentSource::Buffer, lines)
        } else {
            let file = file.clone();
            let (source, text) = self.read_source(&file, &request)?;
            let lines = self.editor.viewport(
                &file.file_id,
                &text,
                file.language.clone(),
                request.from_line as usize,
                request.line_count as usize,
            )?;
            (source, lines)
        };
        let to_line = request.from_line.saturating_add(lines.len() as u32);
        serde_json::to_value(FileReadResult {
            file: document(self.editor.stored(&request.file_id)?).map_err(errors::storage)?,
            save_failure: self.editor.save_failure(&request.file_id),
            source,
            from_line: request.from_line,
            to_line,
            lines,
        })
        .map_err(|_| errors::internal("File read result serialization failed"))
    }

    /// Saves the file now, instead of after the autosave delay or the backoff of a failing
    /// save, and creates it again if it is gone from the disk. The answer is the file as it
    /// is now; the save itself happens on the next tick, and its outcome is `file.saved` or
    /// the `saveFailure` of the file. In a conflict it saves nothing, unless the request says
    /// which text to keep.
    pub fn file_save(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: FileSaveParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid file save parameters"))?;
        if let Some(keep) = &request.keep {
            self.resolve_editor_conflict(connection, keep, &request)?;
        }
        self.editor.save_requested(&request.file_id, self.now_ms());
        serde_json::to_value(FileSaveResult {
            file: document(self.editor.stored(&request.file_id)?).map_err(errors::storage)?,
        })
        .map_err(|_| errors::internal("File save result serialization failed"))
    }

    fn read_source(
        &self,
        file: &EditorFile,
        request: &FileReadParams,
    ) -> Result<(EditorContentSource, SharedText)> {
        let source = request
            .source
            .clone()
            .unwrap_or(EditorContentSource::Buffer);
        if source != EditorContentSource::History && request.version_id.is_some() {
            return Err(errors::invalid("versionId is only valid for history reads"));
        }
        let text = match source {
            EditorContentSource::Buffer => file
                .draft_text
                .clone()
                .unwrap_or_else(|| file.disk_text.clone()),
            EditorContentSource::Disk => file
                .conflict_text
                .clone()
                .unwrap_or_else(|| file.disk_text.clone()),
            EditorContentSource::Draft => file
                .draft_text
                .clone()
                .ok_or_else(|| errors::not_found("File has no draft"))?,
            EditorContentSource::History => {
                let version = request
                    .version_id
                    .as_deref()
                    .ok_or_else(|| errors::invalid("History reads require versionId"))?;
                self.store
                    .file_version(&file.file_id, version)
                    .map_err(errors::storage)?
                    .ok_or_else(|| errors::not_found("File version not found"))?
                    .content
            }
        };
        Ok((source, text))
    }

    fn open_result(
        &self,
        file: &EditorFile,
        line: Option<u32>,
        column: Option<u32>,
    ) -> Result<FileOpenResult> {
        let pane = self
            .panes
            .get(
                file.pane_id
                    .as_deref()
                    .ok_or_else(|| errors::internal("Open file has no pane"))?,
            )
            .ok_or_else(|| errors::internal("Open file has no pane"))?
            .stored
            .pane
            .clone();
        let (mut result, _) = initial_open_result(file, &pane, line, column)?;
        // The file is already open and may be failing to save: the page says so as a read does.
        result.viewport.save_failure = self.editor.save_failure(&file.file_id);
        Ok(result)
    }
}

/// The stored file as it opens again over `disk`, what the disk holds now, and the versions its
/// history gains: a text that reached the disk, and the outside text of a conflict that another
/// change made outside the app, while the file was closed, replaces.
pub(crate) fn reconcile_reopened_file(
    mut file: EditorFile,
    disk: SharedText,
    now_ms: i64,
    created_at: String,
) -> Result<(EditorFile, Vec<StoredFileVersion>)> {
    let known = file.conflict_text.as_ref().unwrap_or(&file.disk_text);
    let changed = disk != *known;
    let mut versions = Vec::new();
    if changed {
        versions.extend(outside_version(&file, created_at.clone()));
    }
    if file.draft_text.as_deref() == Some(&*disk) {
        let author = file
            .draft_author
            .take()
            .ok_or_else(|| errors::internal("Reopened draft has no author"))?;
        file.draft_text = None;
        file.conflict_text = None;
        file.disk_text = disk.clone();
        file.disk_revision = next_revision(file.disk_revision)?;
        file.updated_ms = now_ms;
        let version = stored_version(&file, disk, author, created_at);
        versions.push(version);
        return Ok((file, versions));
    }
    if !changed {
        return Ok((file, versions));
    }
    file.disk_revision = next_revision(file.disk_revision)?;
    file.updated_ms = now_ms;
    if file.draft_text.is_some() {
        file.conflict_text = Some(disk);
        return Ok((file, versions));
    }
    file.revision = next_revision(file.revision)?;
    file.disk_text = disk.clone();
    versions.push(stored_version(&file, disk, filesystem_author(), created_at));
    Ok((file, versions))
}

/// The file a client names to open: a path relative to the workspace, or an absolute path inside
/// it, as a shell gives it. Either way the canonical file must lie in the workspace.
fn resolve_named(editor: &Service, root: &Path, requested: &str) -> Result<ResolvedPath> {
    let path = Path::new(requested);
    if path.is_absolute() {
        editor.resolve_absolute(root, path)
    } else {
        editor.resolve(root, requested)
    }
}

fn open_reply(result: FileOpenResult, pane_only: bool) -> Result<Value> {
    if pane_only {
        Ok(json!({"paneId":result.pane.pane_id}))
    } else {
        serde_json::to_value(result)
            .map_err(|_| errors::internal("File open result serialization failed"))
    }
}

/// `pane.created` for an editor pane, with the writing document when it opens one.
pub(crate) fn pane_created_event(
    pane: &Pane,
    file: &soyeht_protocol::FileDocument,
    writing_document: Option<&soyeht_protocol::WritingDocument>,
) -> Result<(String, Value)> {
    crate::model::pending(&soyeht_protocol::PaneCreatedDraft {
        pane: pane.clone(),
        file: Some(file.clone()),
        writing_document: writing_document.cloned(),
    })
}

pub(crate) fn initial_open_result(
    file: &EditorFile,
    pane: &Pane,
    line: Option<u32>,
    column: Option<u32>,
) -> Result<(FileOpenResult, soyeht_editor::SyntaxDocument)> {
    let text = file.draft_text.as_ref().unwrap_or(&file.disk_text);
    let syntax = soyeht_editor::SyntaxDocument::new(text.clone(), file.language.clone())?;
    let last = syntax.buffer().line_count().saturating_sub(1);
    let from = (line.unwrap_or(0) as usize).min(last);
    syntax.buffer().byte_at(&soyeht_protocol::TextPosition {
        line: from as u32,
        column: column.unwrap_or(0),
    })?;
    let lines = soyeht_editor::project(&syntax, from, INITIAL_VIEWPORT_LINES)?;
    let viewport = FileReadResult {
        file: document(file).map_err(errors::storage)?,
        source: if file.draft_text.is_some() {
            EditorContentSource::Draft
        } else {
            EditorContentSource::Disk
        },
        from_line: from as u32,
        to_line: from.saturating_add(lines.len()) as u32,
        lines,
        // A file opened now has not failed to save; `open_result` says it for one already open.
        save_failure: None,
    };
    Ok((
        FileOpenResult {
            file: viewport.file.clone(),
            pane: pane.clone(),
            viewport,
        },
        syntax,
    ))
}

fn editor_pane(workspace: &soyeht_protocol::Workspace, relative_path: &str) -> Pane {
    let name = Path::new(relative_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(relative_path);
    Pane {
        phrase: format!("Editing {name}"),
        ..model::new_pane(
            PaneMode::Editor,
            workspace.workspace_id.clone(),
            name,
            workspace.path.clone(),
        )
    }
}
