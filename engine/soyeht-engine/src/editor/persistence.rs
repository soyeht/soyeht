use super::service::PreparedEdit;
use crate::{
    core::Core,
    errors::{self, Result},
    model::pending,
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Actor, FileAuthor, FileChangedOnDiskDraft, FileConflictChoice, FileHistoryParams,
    FileHistoryResult, FileRevertParams, FileRevertResult, FileSaveParams, FileWatchParams,
    FileWatchResult, FileWriteParams, FileWriteResult, Role, event, method,
    shared_text::SharedText,
};
use soyeht_store::editor::{EditorFile, StoredFileVersion, document};
use uuid::Uuid;

impl Core {
    pub fn file_write(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: FileWriteParams = parameters(params, "write")?;
        let author = self.file_author(connection)?;
        if request.author != author {
            return Err(errors::unauthorized(
                "File author does not match the connection",
            ));
        }
        let base = revision(&request.base_revision)?;
        let prepared = self.editor.prepare_edit(
            &request.file_id,
            base,
            &request.edits,
            author,
            self.now_ms(),
        )?;
        let result = serde_json::to_value(FileWriteResult {
            file: document(&prepared.file).map_err(errors::storage)?,
            changed_lines: prepared.changed_lines.clone(),
        })
        .map_err(|_| errors::internal("File write result serialization failed"))?;
        self.commit_prepared_edit(connection, method::FILE_WRITE, params, prepared, result)
    }

    /// Persists a prepared buffer change, then applies it to the open document
    /// unless the request is an idempotent repeat.
    pub(super) fn commit_prepared_edit(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        prepared: PreparedEdit,
        result: Value,
    ) -> Result<Value> {
        let file = prepared.file.clone();
        let mutation = self.mutate(connection, method, params, |change| {
            prepared.persist(change)?;
            Ok((result, Vec::new()))
        })?;
        if !mutation.repeated {
            self.editor.commit_edit(prepared);
            self.track_language_file(&file);
        }
        Ok(mutation.result)
    }

    pub fn file_watch(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: FileWatchParams = parameters(params, "watch")?;
        let mut file = self.editor.stored(&request.file_id)?.clone();
        file.watching = request.watch;
        file.updated_ms = self.now_ms();
        let result = serde_json::to_value(FileWatchResult {
            file_id: file.file_id.clone(),
            watching: file.watching,
        })
        .map_err(|_| errors::internal("File watch result serialization failed"))?;
        let saved = file.clone();
        let mutation = self.mutate(connection, method::FILE_WATCH, params, |change| {
            change.save_editor_file(&saved)?;
            Ok((result, Vec::new()))
        })?;
        if !mutation.repeated {
            let file_id = file.file_id.clone();
            *self.editor.stored_mut(&file_id)? = file;
            self.editor.checked_watch(&file_id, self.now_ms());
        }
        Ok(mutation.result)
    }

    pub fn file_history(&self, params: &Value) -> Result<Value> {
        let request: FileHistoryParams = parameters(params, "history")?;
        self.editor.stored(&request.file_id)?;
        let page = self
            .store
            .file_history(
                &request.file_id,
                request.cursor.as_deref(),
                request.limit as usize,
            )
            .map_err(errors::storage)?;
        serde_json::to_value(FileHistoryResult {
            items: page.items,
            next_cursor: page.next_cursor,
        })
        .map_err(|_| errors::internal("File history result serialization failed"))
    }

    pub fn file_revert(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let request: FileRevertParams = parameters(params, "revert")?;
        let current = self.editor.stored(&request.file_id)?.clone();
        if current.revision != revision(&request.base_revision)? {
            return Err(errors::stale_version("File revision changed"));
        }
        let version = self
            .store
            .file_version(&request.file_id, &request.version_id)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::not_found("File version not found"))?;
        let mut file = current;
        let replaced = replaced_versions(&file, &self.timestamp());
        if let Some(disk) = file.conflict_text.take() {
            file.disk_text = disk;
        }
        file.revision = next_revision(file.revision)?;
        file.draft_text = Some(version.content);
        file.draft_author = Some(self.file_author(connection)?);
        file.updated_ms = self.now_ms();
        let result = serde_json::to_value(FileRevertResult {
            file: document(&file).map_err(errors::storage)?,
        })
        .map_err(|_| errors::internal("File revert result serialization failed"))?;
        let saved = file.clone();
        let mutation = self.mutate(connection, method::FILE_REVERT, params, |change| {
            for version in &replaced {
                change.record_file_version(version)?;
            }
            change.save_editor_file(&saved)?;
            Ok((result, Vec::new()))
        })?;
        if !mutation.repeated {
            self.editor.replace(file.clone(), self.now_ms());
            self.track_language_file(&file);
        }
        Ok(mutation.result)
    }

    /// Ends the conflict of the file with the text the person keeps. The other one is in the local
    /// history before it is replaced, in the transaction that stores the choice (ADR 0047).
    ///
    /// The choice names both texts as the person saw them. When either changed since, or the
    /// conflict ended, it is refused and nothing changes, so a client that lost the answer can
    /// send it again.
    pub(super) fn resolve_editor_conflict(
        &mut self,
        connection: &str,
        keep: &FileConflictChoice,
        request: &FileSaveParams,
    ) -> Result<()> {
        self.require_person(connection, "Only a person may choose between two texts")?;
        let (Some(draft), Some(disk)) = (&request.base_revision, &request.disk_revision) else {
            return Err(errors::invalid(
                "A choice between two texts names the draft and the disk version it was shown",
            ));
        };
        let file = self.editor.stored(&request.file_id)?.clone();
        let shown = (revision(draft)?, revision(disk)?);
        if file.conflict_text.is_none() || shown != (file.revision, file.disk_revision) {
            return Err(errors::stale_version(
                "The conflict changed since the choice",
            ));
        }
        match keep {
            FileConflictChoice::Draft => self.keep_draft(file),
            FileConflictChoice::Disk => self.keep_disk_text(file),
        }
    }

    /// The draft becomes a change of the text found on the disk, which the next save replaces. It
    /// keeps its revision, so an edit another client is sending at that moment is not refused.
    fn keep_draft(&mut self, mut file: EditorFile) -> Result<()> {
        let outside = outside_version(&file, self.timestamp());
        let Some(disk) = file.conflict_text.take() else {
            return Ok(());
        };
        let events = vec![conflict_ended(&file, Vec::new())?];
        file.disk_text = disk;
        file.updated_ms = self.now_ms();
        self.persist_editor_system(
            "keep-draft",
            file,
            outside.as_slice(),
            json!({}),
            events,
            true,
        )
    }

    /// The text found on the disk becomes the text of the file, and the draft ends. Nothing is
    /// written to the disk.
    fn keep_disk_text(&mut self, mut file: EditorFile) -> Result<()> {
        let versions = replaced_versions(&file, &self.timestamp());
        let (Some(disk), Some(draft)) = (file.conflict_text.take(), file.draft_text.take()) else {
            return Ok(());
        };
        let events = vec![conflict_ended(&file, changed_lines(&draft, &disk))?];
        file.revision = next_revision(file.revision)?;
        file.disk_text = disk;
        file.draft_author = None;
        file.updated_ms = self.now_ms();
        self.persist_editor_system("keep-disk", file, &versions, json!({}), events, false)
    }

    pub(super) fn apply_disk_change(
        &mut self,
        file: EditorFile,
        disk: SharedText,
        now: i64,
    ) -> Result<()> {
        if file.draft_text.as_deref() == Some(&*disk) {
            return self.finish_editor_save(file, now);
        }
        if file.draft_text.is_some() {
            self.record_editor_conflict(file, disk, now)
        } else {
            self.reload_editor_file(file, disk, now)
        }
    }

    pub(super) fn finish_editor_save(&mut self, mut file: EditorFile, now: i64) -> Result<()> {
        let content = file
            .draft_text
            .take()
            .ok_or_else(|| errors::internal("Due editor save has no draft"))?;
        let author = file
            .draft_author
            .take()
            .ok_or_else(|| errors::internal("Due editor save has no author"))?;
        file.disk_revision = next_revision(file.disk_revision)?;
        file.disk_text = content.clone();
        file.updated_ms = now;
        let version = stored_version(&file, content, author.clone(), self.timestamp());
        self.persist_saved(file, version, author)
    }

    /// Stores a file whose draft reached the disk, with the version written, and announces it. A
    /// conflict it was in has ended, and the outside text goes into the history before.
    pub(super) fn persist_saved(
        &mut self,
        mut file: EditorFile,
        version: StoredFileVersion,
        author: FileAuthor,
    ) -> Result<()> {
        let mut versions = Vec::from_iter(outside_version(&file, self.timestamp()));
        versions.push(version);
        file.conflict_text = None;
        let wire = document(&file).map_err(errors::storage)?;
        let result = json!({"file":wire});
        let events = vec![(event::FILE_SAVED.into(), json!({"file":wire,"by":author}))];
        self.persist_editor_system("save", file, &versions, result, events, true)
    }

    fn reload_editor_file(
        &mut self,
        mut file: EditorFile,
        disk: SharedText,
        now: i64,
    ) -> Result<()> {
        let changed = changed_lines(&file.disk_text, &disk);
        file.revision = next_revision(file.revision)?;
        file.disk_revision = next_revision(file.disk_revision)?;
        file.disk_text = disk.clone();
        file.updated_ms = now;
        let author = filesystem_author();
        let version = stored_version(&file, disk, author, self.timestamp());
        let event = json!({
            "fileId":file.file_id,
            "diskRevision":file.disk_revision.to_string(),
            "changedLines":changed
        });
        self.persist_editor_system(
            "reload",
            file,
            &[version],
            json!({}),
            vec![(event::FILE_CHANGED_ON_DISK.into(), event)],
            false,
        )
    }

    fn record_editor_conflict(
        &mut self,
        mut file: EditorFile,
        disk: SharedText,
        now: i64,
    ) -> Result<()> {
        let base = file.disk_revision;
        // The text of an earlier outside change is replaced by this one.
        let earlier = outside_version(&file, self.timestamp());
        file.disk_revision = next_revision(file.disk_revision)?;
        file.conflict_text = Some(disk);
        file.updated_ms = now;
        let event = json!({
            "fileId":file.file_id,
            "baseRevision":base.to_string(),
            "draftRevision":file.revision.to_string(),
            "diskRevision":file.disk_revision.to_string()
        });
        self.persist_editor_system(
            "conflict",
            file,
            earlier.as_slice(),
            json!({}),
            vec![(event::FILE_CONFLICT.into(), event)],
            true,
        )
    }

    fn persist_editor_system(
        &mut self,
        action: &str,
        file: EditorFile,
        versions: &[StoredFileVersion],
        result: Value,
        events: Vec<(String, Value)>,
        preserve_syntax: bool,
    ) -> Result<()> {
        let key = format!("{action}:{}:{}", file.file_id, file.disk_revision);
        let saved = file.clone();
        let mutation = StorePort::mutate(&mut self.store, "engine-editor", &key, &key, |change| {
            change.save_editor_file(&saved)?;
            for version in versions {
                change.record_file_version(version)?;
            }
            Ok((result, events))
        })
        .map_err(errors::storage)?;
        if preserve_syntax {
            self.editor
                .replace_preserving_syntax(file.clone(), self.now_ms());
        } else {
            self.editor.replace(file.clone(), self.now_ms());
        }
        self.publish(&mutation.events)?;
        self.track_language_file(&file);
        Ok(())
    }

    /// Refuses a request that only a person makes, with `refusal`, when an agent sent it.
    pub(super) fn require_person(&self, connection: &str, refusal: &str) -> Result<()> {
        require_person(&self.file_author(connection)?, refusal)
    }

    pub(crate) fn file_author(&self, connection: &str) -> Result<FileAuthor> {
        let actor = self
            .clients
            .get(connection)
            .and_then(|client| client.actor.clone())
            .ok_or_else(|| errors::unauthorized("File connection is not authenticated"))?;
        let name = match actor.role {
            Role::HumanLocal | Role::HumanDevice => "you".into(),
            Role::Agent | Role::Chief => self
                .panes
                .get(actor.pane_id.as_deref().unwrap_or_default())
                .map(|pane| pane.stored.pane.name.clone())
                .ok_or_else(|| errors::unauthorized("Bound agent pane is unavailable"))?,
        };
        Ok(FileAuthor { actor, name })
    }
}

/// Refuses what only a person does, with `refusal`, when `author` is an agent.
pub(crate) fn require_person(author: &FileAuthor, refusal: &str) -> Result<()> {
    match author.actor.role {
        Role::HumanLocal | Role::HumanDevice => Ok(()),
        Role::Agent | Role::Chief => Err(errors::forbidden_role(refusal)),
    }
}

pub(super) fn parameters<T: serde::de::DeserializeOwned>(params: &Value, name: &str) -> Result<T> {
    serde_json::from_value(params.clone())
        .map_err(|_| errors::invalid(format!("Invalid file {name} parameters")))
}

pub(super) fn revision(value: &str) -> Result<u64> {
    value
        .parse()
        .map_err(|_| errors::invalid("Invalid file revision"))
}

pub(super) fn next_revision(current: u64) -> Result<u64> {
    current
        .checked_add(1)
        .ok_or_else(|| errors::internal("File revision exhausted"))
}

pub(crate) fn stored_version(
    file: &EditorFile,
    content: SharedText,
    author: FileAuthor,
    created_at: String,
) -> StoredFileVersion {
    StoredFileVersion {
        version: soyeht_protocol::FileVersion {
            version_id: Uuid::new_v4().to_string(),
            file_id: file.file_id.clone(),
            revision: file.revision.to_string(),
            created_at,
            author,
            byte_count: content.len().to_string(),
        },
        content,
    }
}

/// Tells every client to read the file again: a person chose between the texts of its conflict,
/// and `changed_lines` of the draft are other ones now.
fn conflict_ended(file: &EditorFile, changed_lines: Vec<u32>) -> Result<(String, Value)> {
    pending(&FileChangedOnDiskDraft {
        file_id: file.file_id.clone(),
        disk_revision: file.disk_revision.to_string(),
        changed_lines,
    })
}

/// The history version of the text another program left on the disk, while `file` is in a
/// conflict with it.
pub(super) fn outside_version(file: &EditorFile, created_at: String) -> Option<StoredFileVersion> {
    let text = file.conflict_text.clone()?;
    Some(stored_version(file, text, filesystem_author(), created_at))
}

/// The history versions of the texts that a request replaces when it puts another one in the buffer:
/// in a conflict the text found on the disk, then the draft that is not saved, unless it says what
/// the disk does. The history drops its oldest version first, and the draft is in no other place.
fn replaced_versions(file: &EditorFile, created_at: &str) -> Vec<StoredFileVersion> {
    let outside = outside_version(file, created_at.into());
    let unsaved = file.draft_text.clone();
    let unsaved = unsaved.filter(|text| outside.is_some() || *text != file.disk_text);
    let draft = unsaved.zip(file.draft_author.clone());
    let draft = draft.map(|(text, author)| stored_version(file, text, author, created_at.into()));
    outside.into_iter().chain(draft).collect()
}

pub(super) fn filesystem_author() -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::HumanLocal,
            client: "filesystem".into(),
            device_id: None,
            pane_id: None,
        },
        name: "external change".into(),
    }
}

fn changed_lines(before: &str, after: &str) -> Vec<u32> {
    let before: Vec<_> = before.split('\n').collect();
    let after: Vec<_> = after.split('\n').collect();
    let count = before.len().max(after.len());
    (0..count)
        .filter(|index| before.get(*index) != after.get(*index))
        .take(soyeht_protocol::limits::EDITOR_VIEWPORT_LINES)
        .filter_map(|index| u32::try_from(index).ok())
        .collect()
}
