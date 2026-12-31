use super::{
    disk_effects::job_key,
    persistence::{next_revision, stored_version},
    save_failure::ReadOnly,
    service::{FileSystemPort, read_disk_from, resolve_absolute_if_contained},
};
use crate::{
    agents::filesystem::{self, Located},
    core::Core,
    errors::{self, Result},
    model,
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Actor, DiffHunk, EditorReviewCommentParams, EditorReviewCommentResult, EditorReviewParams,
    EditorReviewResult, ErrorKind, FileAuthor, PaneState, Role, TextPosition, TextRange, event,
    method, shared_text::SharedText,
};
use soyeht_store::{
    database::Change,
    editor::{EditorAgentReview, EditorFile, StoredFileVersion, document},
};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct AgentWriteChange {
    file: EditorFile,
    version: StoredFileVersion,
    review: Option<EditorAgentReview>,
}

impl AgentWriteChange {
    pub(crate) fn persist(&self, change: &Change<'_>) -> soyeht_store::database::Result<()> {
        change.save_editor_file(&self.file)?;
        change.record_file_version(&self.version)?;
        if let Some(review) = &self.review {
            change.save_editor_agent_review(review)?;
        } else {
            change.clear_editor_agent_review(&self.file.file_id)?;
        }
        Ok(())
    }
}

/// The write of an agent to a file the editor has open: what its work off the lock needs, copied
/// under it, and what the editor's file is compared with once the text is on the disk.
pub(crate) struct AgentWrite {
    files: Arc<dyn FileSystemPort>,
    /// The file that the lookup of the write found.
    file: Located,
    file_id: String,
    /// The text the editor knows the disk to hold.
    known: SharedText,
    /// The revision of the editor's file when the write was decided.
    revision: u64,
    content: SharedText,
    pane_id: String,
    author: FileAuthor,
}

impl AgentWrite {
    /// The key of the disk jobs of the file: one runs at a time.
    pub(crate) fn job_key(&self) -> String {
        job_key(&self.file_id)
    }

    /// Puts the text on the disk if the disk still holds what the editor knew. A write that began
    /// before the engine stopped (`recovering`) is only looked for.
    pub(crate) fn run(&self, recovering: bool) -> Result<()> {
        filesystem::require_unmoved(&self.file)?;
        let written = if recovering {
            read_disk_from(&*self.files, &self.file.path)? == self.content
        } else {
            self.files
                .write_text_if_unchanged(
                    &self.file.path,
                    &self.known,
                    &self.content,
                    ReadOnly::Replace,
                )
                .map_err(errors::io)?
        };
        if written {
            return Ok(());
        }
        Err(errors::stale_version(
            "Agent write found a concurrent disk change",
        ))
    }
}

/// Finds the file of an agent's write as the editor names it, off the lock.
pub(crate) struct EditorLookup {
    files: Arc<dyn FileSystemPort>,
    workspace_root: PathBuf,
}

impl EditorLookup {
    /// The path of `file` in the workspace, if it is one of its files. The editor has no name for a
    /// file that is not there.
    pub(crate) fn run(&self, file: &Located) -> Result<Option<String>> {
        if !file.exists {
            return Ok(None);
        }
        let found = resolve_absolute_if_contained(&*self.files, &self.workspace_root, &file.path)?;
        Ok(found.map(|found| found.relative))
    }
}

pub(crate) struct PreparedAgentWrite {
    pub(crate) change: AgentWriteChange,
    pub(crate) events: Vec<(String, Value)>,
}

impl Core {
    /// What the lookup of a file that the agent of `pane_id` writes needs of the editor.
    pub(crate) fn editor_lookup(&self, pane_id: &str) -> Result<EditorLookup> {
        let workspace =
            model::workspace(&self.store, &self.pane(pane_id)?.stored.pane.workspace_id)?;
        Ok(EditorLookup {
            files: Arc::clone(&self.editor.files),
            workspace_root: workspace.path.into(),
        })
    }

    /// The write of `content` to `located`, which is `relative` in the workspace of the agent, if the
    /// editor has that file open. It is refused here, before a byte is written,
    /// when the editor could not record it.
    pub(crate) fn prepare_agent_write(
        &self,
        pane_id: &str,
        located: &Located,
        relative: &str,
        content: &str,
    ) -> Result<Option<AgentWrite>> {
        let pane = &self.pane(pane_id)?.stored.pane;
        let Some(file) = self
            .store
            .editor_file_for_path(&pane.workspace_id, relative)
            .map_err(errors::storage)?
        else {
            return Ok(None);
        };
        if !self.editor.is_open(&file.file_id) {
            return Ok(None);
        }
        if file.draft_text.is_some() || file.conflict_text.is_some() {
            return Err(errors::stale_version(
                "Agent write requires a clean editor file",
            ));
        }
        self.review_baseline(&file, file.revision, pane_id)?;
        Ok(Some(AgentWrite {
            files: Arc::clone(&self.editor.files),
            file: located.clone(),
            file_id: file.file_id,
            known: file.disk_text,
            revision: file.revision,
            content: content.into(),
            pane_id: pane_id.into(),
            author: self.agent_file_author(pane_id)?,
        }))
    }

    /// The text the agent's review of `file` starts from. An earlier review of the same agent goes
    /// on if it is that of `revision`.
    fn review_baseline(&self, file: &EditorFile, revision: u64, pane_id: &str) -> Result<String> {
        let previous = self
            .store
            .editor_agent_review(&file.file_id)
            .map_err(errors::storage)?;
        review_baseline(previous.as_ref(), file, revision, pane_id)
    }

    /// What the editor records of `write`, whose text is on the disk. `None` when there is nothing
    /// to record with it.
    pub(crate) fn agent_write_change(
        &mut self,
        write: &AgentWrite,
    ) -> Result<Option<PreparedAgentWrite>> {
        let current = if self.editor.is_open(&write.file_id) {
            Some(self.editor.stored(&write.file_id)?.clone())
        } else {
            // Its tab closed meanwhile: the stored row is the file.
            let stored = self.store.editor_file(&write.file_id);
            stored.map_err(errors::storage)?
        };
        let Some(mut file) = current.filter(|file| file.disk_text != write.content) else {
            return Ok(None);
        };
        let Some(baseline) = self.baseline_after_write(&file, write)? else {
            // Somebody typed in it meanwhile. That text does not have the agent's, so it is judged
            // as a draft whose file changed on the disk: both are kept, and the person chooses.
            self.apply_disk_change(file, write.content.clone(), self.now_ms())?;
            return Ok(None);
        };
        file.draft_text = None;
        file.draft_author = None;
        file.revision = next_revision(file.revision)?;
        file.disk_revision = next_revision(file.disk_revision)?;
        file.disk_text = write.content.clone();
        file.updated_ms = self.now_ms();
        let diff = self.vcs.review(&write.content, &baseline)?;
        let author = &write.author;
        let review = (!diff.hunks.is_empty()).then(|| EditorAgentReview {
            file_id: file.file_id.clone(),
            revision: file.revision,
            pane_id: write.pane_id.clone(),
            author: author.clone(),
            baseline_text: baseline,
            updated_ms: self.now_ms(),
        });
        let text = write.content.clone();
        let version = stored_version(&file, text, author.clone(), self.timestamp());
        let events = agent_write_events(&file, &write.pane_id, author, diff.hunks)?;
        Ok(Some(PreparedAgentWrite {
            change: AgentWriteChange {
                file,
                version,
                review,
            },
            events,
        }))
    }

    /// The text the review of `write` starts from, or `None` when the editor's file is no longer
    /// the one the write replaced. What was typed and undone meanwhile left it as it was.
    fn baseline_after_write(
        &self,
        file: &EditorFile,
        write: &AgentWrite,
    ) -> Result<Option<String>> {
        let undone = |draft: &SharedText| *draft == write.known;
        if file.conflict_text.is_some()
            || file.disk_text != write.known
            || !file.draft_text.as_ref().is_none_or(undone)
        {
            return Ok(None);
        }
        match self.review_baseline(file, write.revision, &write.pane_id) {
            Err(error) if errors::kind(&error) == ErrorKind::StaleVersion => Ok(None),
            baseline => baseline.map(Some),
        }
    }

    pub(crate) fn install_agent_write(&mut self, write: AgentWriteChange) {
        self.editor.replace(write.file.clone(), self.now_ms());
        self.track_language_file(&write.file);
    }

    /// Records the write of an agent that no longer waits for its answer.
    pub(crate) fn save_agent_write(&mut self, write: PreparedAgentWrite) -> Result<()> {
        let PreparedAgentWrite { change, events } = write;
        let key = Uuid::new_v4().to_string();
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-editor",
            &key,
            "agent-write",
            |tx| {
                change.persist(tx)?;
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        self.install_agent_write(change);
        self.publish(&mutation.events)
    }

    pub fn editor_review(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        let request: EditorReviewParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid editor review parameters"))?;
        let base = parse_revision(&request.base_revision)?;
        let current = self.editor.stored(&request.file_id)?.clone();
        let review = self
            .store
            .editor_agent_review(&request.file_id)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::not_found("Agent review not found"))?;
        if current.revision != base || review.revision != base {
            return Err(errors::stale_version("Agent review revision changed"));
        }
        if current.conflict_text.is_some()
            || (current.draft_text.is_some() && !self.editor.is_review_draft(&current))
        {
            return Err(errors::stale_version("Agent review file is not clean"));
        }
        let resolved =
            self.resolve_review(method, connection, current, review, &request.hunk_id)?;
        let result = serde_json::to_value(EditorReviewResult {
            file: document(&resolved.file).map_err(errors::storage)?,
            hunk_id: request.hunk_id,
        })
        .map_err(|_| errors::internal("Editor review result serialization failed"))?;
        let saved = resolved.clone();
        let mutation = self.mutate(connection, method, params, |change| {
            saved.persist(change)?;
            Ok((result, saved.events.clone()))
        })?;
        if !mutation.repeated {
            self.editor.replace(resolved.file.clone(), self.now_ms());
            if method == method::EDITOR_REVIEW_REJECT {
                self.editor
                    .mark_review_draft(&resolved.file.file_id, resolved.file.revision);
                self.start_pending_save(&resolved.file.file_id);
            }
            self.track_language_file(&resolved.file);
        }
        Ok(mutation.result)
    }

    pub fn editor_review_comment(&mut self, connection: &str, params: &Value) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::EDITOR_REVIEW_COMMENT, params)?
        {
            return Ok(result);
        }
        let request: EditorReviewCommentParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid editor review comment parameters"))?;
        let (pane_id, text) = self.review_comment_context(connection, &request)?;
        let comment_id = Uuid::new_v4().to_string();
        if !self.review_author_is_live(&pane_id) {
            return self.finish_undelivered_comment(connection, params, comment_id);
        }
        let task_feedback = self.prepare_editor_change_request(&pane_id, &comment_id, &text)?;
        let task_id = task_feedback
            .as_ref()
            .map(|feedback| feedback.task_id().to_owned());
        let mut state = self.agent_state(&pane_id)?;
        state.enqueue_feedback(
            format!("task-feedback:editor:{comment_id}"),
            text,
            self.timestamp(),
        )?;
        let mut events = task_feedback
            .as_ref()
            .map_or_else(Vec::new, |feedback| feedback.events());
        events.push(crate::agents::methods::queued(
            &pane_id,
            &state,
            self.now_ms(),
            None,
        )?);
        let result = review_comment_result(comment_id, task_id, true)?;
        let saved = self.pane(&pane_id)?.stored.clone();
        let changes = crate::agents::Changes {
            events,
            task_editor_feedback: task_feedback,
            ..crate::agents::Changes::default()
        };
        Ok(self
            .commit_agent(
                saved,
                state,
                changes,
                Some((connection, method::EDITOR_REVIEW_COMMENT, params)),
                result,
            )?
            .result)
    }

    fn review_comment_context(
        &self,
        connection: &str,
        request: &EditorReviewCommentParams,
    ) -> Result<(String, String)> {
        self.require_person(
            connection,
            "Only a person may request an editor review change",
        )?;
        let body = request.body.trim();
        if body.is_empty() {
            return Err(errors::invalid("Review comment must not be empty"));
        }
        let file = self.editor.stored(&request.file_id)?;
        let review = self
            .store
            .editor_agent_review(&request.file_id)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::not_found("Agent review not found"))?;
        if review.revision != file.revision {
            return Err(errors::stale_version("Agent review revision changed"));
        }
        if file.conflict_text.is_some()
            || (file.draft_text.is_some() && !self.editor.is_review_draft(file))
        {
            return Err(errors::stale_version("Agent review file is not clean"));
        }
        let text = file.draft_text.as_ref().unwrap_or(&file.disk_text).clone();
        validate_comment_range(text, &request.range)?;
        let location = line_location(&file.relative_path, &request.range.start)?;
        let text = format!("Change request at {location}\n\n{body}");
        if text.len() > soyeht_protocol::limits::PROMPT_BYTES {
            return Err(errors::invalid(
                "Review comment and location exceed the prompt limit",
            ));
        }
        Ok((review.pane_id, text))
    }

    fn review_author_is_live(&self, pane_id: &str) -> bool {
        self.agents.has(pane_id)
            && self.panes.get(pane_id).is_some_and(|pane| {
                !pane.stored.closed && pane.stored.pane.state != PaneState::Dead
            })
    }

    fn finish_undelivered_comment(
        &mut self,
        connection: &str,
        params: &Value,
        comment_id: String,
    ) -> Result<Value> {
        let result = review_comment_result(comment_id, None, false)?;
        Ok(self
            .mutate(connection, method::EDITOR_REVIEW_COMMENT, params, |_| {
                Ok((result, Vec::new()))
            })?
            .result)
    }

    fn resolve_review(
        &self,
        method: &str,
        connection: &str,
        mut file: EditorFile,
        mut review: EditorAgentReview,
        hunk_id: &str,
    ) -> Result<ResolvedReview> {
        let current = file.draft_text.as_ref().unwrap_or(&file.disk_text).clone();
        if method == method::EDITOR_REVIEW_ACCEPT {
            review.baseline_text =
                self.vcs
                    .accept_hunk(&current, &review.baseline_text, hunk_id)?;
        } else {
            let next = self
                .vcs
                .reject_hunk(&current, &review.baseline_text, hunk_id)?;
            file.revision = next_revision(file.revision)?;
            file.draft_text = Some(next.into());
            file.draft_author = Some(self.file_author(connection)?);
            file.updated_ms = self.now_ms();
            review.revision = file.revision;
        }
        let next_text = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let diff = self.vcs.review(next_text, &review.baseline_text)?;
        let pending = !diff.hunks.is_empty();
        let events = review_events(&file, &review, diff.hunks)?;
        Ok(ResolvedReview {
            file,
            review: pending.then_some(review),
            events,
        })
    }

    fn agent_file_author(&self, pane_id: &str) -> Result<FileAuthor> {
        let pane = self
            .panes
            .get(pane_id)
            .ok_or_else(|| errors::not_found("Agent pane not found"))?;
        let role = self.agent_state(pane_id)?.mcp_role;
        if !matches!(role, Role::Agent | Role::Chief) {
            return Err(errors::internal("Agent pane has an invalid author role"));
        }
        Ok(FileAuthor {
            actor: Actor {
                role,
                client: "agent-session".into(),
                device_id: None,
                pane_id: Some(pane_id.into()),
            },
            name: pane.stored.pane.name.clone(),
        })
    }
}

#[derive(Clone)]
struct ResolvedReview {
    file: EditorFile,
    review: Option<EditorAgentReview>,
    events: Vec<(String, Value)>,
}

impl ResolvedReview {
    fn persist(&self, change: &Change<'_>) -> soyeht_store::database::Result<()> {
        change.save_editor_file(&self.file)?;
        if let Some(review) = &self.review {
            change.save_editor_agent_review(review)?;
        } else {
            change.clear_editor_agent_review(&self.file.file_id)?;
        }
        Ok(())
    }
}

fn review_baseline(
    review: Option<&EditorAgentReview>,
    file: &EditorFile,
    revision: u64,
    pane_id: &str,
) -> Result<String> {
    let Some(review) = review else {
        return Ok(file.disk_text.to_string());
    };
    // Nobody can see or resolve a review of neither the file as it is nor the text replaced.
    if review.revision != file.revision && review.revision != revision {
        return Ok(file.disk_text.to_string());
    }
    if review.pane_id != pane_id || review.revision != revision {
        return Err(errors::stale_version(
            "Another editor review must be resolved first",
        ));
    }
    Ok(review.baseline_text.clone())
}

fn agent_write_events(
    file: &EditorFile,
    pane_id: &str,
    author: &FileAuthor,
    hunks: Vec<soyeht_vcs::Hunk>,
) -> Result<Vec<(String, Value)>> {
    let wire = document(file).map_err(errors::storage)?;
    Ok(vec![
        (event::FILE_SAVED.into(), json!({"file":wire,"by":author})),
        (
            event::EDITOR_REVIEW_REQUESTED.into(),
            review_event(file, pane_id, hunks, author),
        ),
        (
            event::EDITOR_AGENT_CURSOR.into(),
            json!({"fileId":file.file_id,"paneId":pane_id,"name":author.name,"position":end_position(&file.disk_text)?}),
        ),
    ])
}

fn review_events(
    file: &EditorFile,
    review: &EditorAgentReview,
    hunks: Vec<soyeht_vcs::Hunk>,
) -> Result<Vec<(String, Value)>> {
    Ok(vec![(
        event::EDITOR_REVIEW_REQUESTED.into(),
        review_event(file, &review.pane_id, hunks, &review.author),
    )])
}

fn review_event(
    file: &EditorFile,
    pane_id: &str,
    hunks: Vec<soyeht_vcs::Hunk>,
    author: &FileAuthor,
) -> Value {
    let hunks: Vec<DiffHunk> = hunks
        .into_iter()
        .map(|hunk| crate::vcs::wire_hunk(hunk, Some(author)))
        .collect();
    json!({"fileId":file.file_id,"revision":file.revision.to_string(),"paneId":pane_id,"hunks":hunks})
}

fn end_position(text: &str) -> Result<TextPosition> {
    let line = u32::try_from(text.bytes().filter(|byte| *byte == b'\n').count())
        .map_err(|_| errors::internal("Agent cursor line exceeds the protocol"))?;
    let column = u32::try_from(
        text.rsplit('\n')
            .next()
            .unwrap_or_default()
            .encode_utf16()
            .count(),
    )
    .map_err(|_| errors::internal("Agent cursor column exceeds the protocol"))?;
    Ok(TextPosition { line, column })
}

fn parse_revision(value: &str) -> Result<u64> {
    value
        .parse()
        .map_err(|_| errors::invalid("Invalid editor review revision"))
}

fn validate_comment_range(text: SharedText, range: &TextRange) -> Result<()> {
    let buffer = soyeht_editor::TextBuffer::new(text);
    let start = buffer.byte_at(&range.start)?;
    let end = buffer.byte_at(&range.end)?;
    if start > end {
        return Err(errors::invalid("Review comment range is reversed"));
    }
    Ok(())
}

fn line_location(path: &str, position: &TextPosition) -> Result<String> {
    let line = position
        .line
        .checked_add(1)
        .ok_or_else(|| errors::invalid("Review comment line exceeds its range"))?;
    let column = position
        .column
        .checked_add(1)
        .ok_or_else(|| errors::invalid("Review comment column exceeds its range"))?;
    Ok(format!("{path}:{line}:{column}"))
}

fn review_comment_result(
    comment_id: String,
    task_id: Option<String>,
    delivered: bool,
) -> Result<Value> {
    serde_json::to_value(EditorReviewCommentResult {
        comment_id,
        task_id,
        delivered,
    })
    .map_err(|_| errors::internal("Editor review comment result serialization failed"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::EditorLanguage;

    #[test]
    fn review_baseline_ignores_superseded_revision_and_blocks_other_agent_on_current() {
        let author = FileAuthor {
            actor: Actor {
                role: Role::Agent,
                client: "agent-session".into(),
                device_id: None,
                pane_id: Some("pane-a".into()),
            },
            name: "agent".into(),
        };
        let file = EditorFile {
            file_id: "file-1".into(),
            pane_id: Some("editor-1".into()),
            workspace_id: "ws-1".into(),
            relative_path: "main.rs".into(),
            language: EditorLanguage::Rust,
            revision: 3,
            disk_revision: 3,
            disk_text: "edited\n".into(),
            draft_text: None,
            conflict_text: None,
            draft_author: None,
            updated_ms: 10,
            watching: true,
        };
        let stale = EditorAgentReview {
            file_id: file.file_id.clone(),
            revision: 2,
            pane_id: "pane-a".into(),
            author,
            baseline_text: "before\n".into(),
            updated_ms: 0,
        };
        assert_eq!(
            review_baseline(Some(&stale), &file, 3, "pane-a").unwrap(),
            "edited\n"
        );
        assert_eq!(
            review_baseline(Some(&stale), &file, 3, "pane-b").unwrap(),
            "edited\n"
        );
        let current = EditorAgentReview {
            revision: 3,
            ..stale
        };
        assert_eq!(
            review_baseline(Some(&current), &file, 3, "pane-a").unwrap(),
            "before\n"
        );
        // Another agent's write, or one of its own that started before that review.
        for (revision, pane) in [(3, "pane-b"), (2, "pane-a")] {
            let blocked = review_baseline(Some(&current), &file, revision, pane).unwrap_err();
            assert_eq!(errors::kind(&blocked), ErrorKind::StaleVersion);
        }
    }
}
