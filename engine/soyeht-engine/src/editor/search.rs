use super::persistence::{next_revision, stored_version};
use super::project_reader::ProjectReader;
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    offload::Offload,
    ports::StorePort,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_protocol::{
    ErrorKind, FileAuthor, FileSearchMatch, FileSearchParams, FileSearchResult, FileSearchScope,
    TextEdit, event, method, shared_text::SharedText,
};
use soyeht_store::editor::{
    EditorFile, ProjectReplacement, ProjectReplacementItem, StoredFileVersion, document,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// A search walks and reads the whole project, off the Core lock.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(60);

struct PlannedFile {
    project: super::ProjectFile,
    disk: String,
    before_hash: String,
    after_hash: String,
    replaced: u32,
    matches: Vec<FileSearchMatch>,
}

impl Core {
    /// A search walks and reads the project off the Core lock (ADR 0079); a
    /// replacement plans off the lock and verifies and writes under it.
    pub fn file_search(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let request: FileSearchParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid file search parameters"))?;
        let root = PathBuf::from(model::workspace(&self.store, &request.workspace_id)?.path);
        let reader = self.editor.project_reader(&request.workspace_id);
        if request.replacement.is_some() {
            return self.replace_project(connection, params, (request, reader, root));
        }
        let connection = connection.to_owned();
        let params = params.clone();
        Ok(Outcome::Offload(
            Offload::new(
                "File search timed out",
                SEARCH_TIMEOUT,
                move || {
                    let files = reader.project_files(&root)?;
                    let items = match request.scope.clone().unwrap_or(FileSearchScope::Content) {
                        FileSearchScope::Content => {
                            search_project_content(&request, &reader, &files)?
                        }
                        FileSearchScope::Path => search_project_paths(&request, &files)?,
                    };
                    search_result(items, 0)
                },
                move |core, result| {
                    let result = result?;
                    let mutation =
                        core.mutate(&connection, method::FILE_SEARCH, &params, |_| {
                            Ok((result, Vec::new()))
                        })?;
                    Ok(Outcome::Reply(mutation.result))
                },
            )
            .concurrent(),
        ))
    }

    fn replace_project(
        &mut self,
        connection: &str,
        params: &Value,
        (request, reader, root): (FileSearchParams, ProjectReader, PathBuf),
    ) -> Result<Outcome> {
        if request
            .scope
            .as_ref()
            .is_some_and(|scope| *scope != FileSearchScope::Content)
        {
            return Err(errors::invalid(
                "Replacement is only valid for content search",
            ));
        }
        if let Some(result) = self.repeated_mutation(connection, method::FILE_SEARCH, params)? {
            return Ok(Outcome::Reply(result));
        }
        let identity = self.replacement_identity(connection, params, &request)?;
        if let Some(result) = self.resume_replacement(connection, params, &request, &identity)? {
            return Ok(Outcome::Reply(result));
        }
        // One at a time in a workspace: another would plan from files this one is about to write.
        let key = format!("editor.replace:{}", request.workspace_id);
        if self.background.is_held(&key) {
            return Err(errors::stale_version(
                "Another replacement is running in this project; try again when it has ended",
            ));
        }
        let author = self.file_author(connection)?;
        self.background.hold(&key, SEARCH_TIMEOUT * 2);
        let (connection, params) = (connection.to_owned(), params.clone());
        Ok(Outcome::Offload(
            Offload::new(
                "File search timed out",
                SEARCH_TIMEOUT,
                move || {
                    let scan = scan_replacement(&request, &reader, &root)?;
                    Ok((request, scan))
                },
                move |core, result| {
                    core.background.release(&key);
                    let (request, scan) = result?;
                    core.commit_replacement(&connection, &params, &request, identity, author, scan)
                        .map(Outcome::Reply)
                },
            )
            .concurrent(),
        ))
    }

    fn resume_replacement(
        &mut self,
        connection: &str,
        params: &Value,
        request: &FileSearchParams,
        identity: &(String, String),
    ) -> Result<Option<Value>> {
        let Some(journal) = self
            .store
            .file_replacement(&identity.0, &request.idempotency_key)
            .map_err(errors::storage)?
        else {
            return Ok(None);
        };
        if journal.fingerprint != identity.1 {
            return Err(errors::idempotency_conflict(
                "Idempotency key belongs to another replacement",
            ));
        }
        self.apply_replacement_items(&journal)?;
        self.finish_replacement(connection, params, &journal)
            .map(Some)
    }

    fn commit_replacement(
        &mut self,
        connection: &str,
        params: &Value,
        request: &FileSearchParams,
        identity: (String, String),
        author: FileAuthor,
        (planned, listed): (Vec<PlannedFile>, HashSet<String>),
    ) -> Result<Value> {
        model::workspace(&self.store, &request.workspace_id)?;
        self.refuse_dirty_open_match(request, &listed)?;
        let (files, items, matches) = self.verify_planned_replacement(request, planned)?;
        self.abandon_stale_replacements(&request.workspace_id)?;
        if items.is_empty() {
            return self.finish_empty_replacement(connection, params, matches);
        }
        let total_replaced = u32::try_from(matches.len())
            .map_err(|_| errors::internal("Replacement count exceeds the protocol"))?;
        let journal = ProjectReplacement {
            operation_id: Uuid::new_v4().to_string(),
            scope: identity.0,
            idempotency_key: request.idempotency_key.clone(),
            fingerprint: identity.1,
            workspace_id: request.workspace_id.clone(),
            query: request.query.clone(),
            replacement: request.replacement.clone().unwrap_or_default(),
            case_sensitive: request.case_sensitive,
            author,
            matches,
            total_replaced,
            created_ms: self.now_ms(),
            items,
        };
        let journal = self
            .store
            .begin_file_replacement(&journal, &files)
            .map_err(errors::storage)?;
        self.apply_replacement_items(&journal)?;
        self.finish_replacement(connection, params, &journal)
    }

    fn abandon_stale_replacements(&mut self, workspace_id: &str) -> Result<()> {
        let stale: Vec<String> = self
            .store
            .active_file_replacements()
            .map_err(errors::storage)?
            .into_iter()
            .filter(|op| op.workspace_id == workspace_id)
            .map(|op| op.operation_id)
            .collect();
        for operation_id in stale {
            self.abandon_replacement(&operation_id)?;
        }
        Ok(())
    }

    fn abandon_replacement(&mut self, operation_id: &str) -> Result<()> {
        let key = format!("replace-abandon:{operation_id}");
        StorePort::mutate(&mut self.store, "engine-editor", &key, &key, |change| {
            change.abandon_file_replacement(operation_id)?;
            Ok((json!({}), Vec::new()))
        })
        .map_err(errors::storage)?;
        Ok(())
    }

    fn refuse_dirty_open_match(
        &self,
        request: &FileSearchParams,
        listed: &HashSet<String>,
    ) -> Result<()> {
        let matcher = soyeht_editor::ContentMatcher::new(&request.query, request.case_sensitive)?;
        for file in self.editor.open_files() {
            if file.workspace_id == request.workspace_id
                && listed.contains(&file.relative_path)
                && (file.draft_text.is_some() || file.conflict_text.is_some())
                && !matcher
                    .search(
                        file.draft_text.as_deref().unwrap_or(&file.disk_text),
                        None,
                        1,
                    )?
                    .matches
                    .is_empty()
            {
                return Err(errors::stale_version(
                    "Project replacement includes a dirty file",
                ));
            }
        }
        Ok(())
    }

    fn verify_planned_replacement(
        &self,
        request: &FileSearchParams,
        planned: Vec<PlannedFile>,
    ) -> Result<(
        Vec<EditorFile>,
        Vec<ProjectReplacementItem>,
        Vec<FileSearchMatch>,
    )> {
        let (mut files, mut items, mut matches) = (Vec::new(), Vec::new(), Vec::new());
        for entry in planned {
            let stored = self
                .store
                .editor_file_for_path(&request.workspace_id, &entry.project.relative)
                .map_err(errors::storage)?;
            if stored
                .as_ref()
                .is_some_and(|f| f.draft_text.is_some() || f.conflict_text.is_some())
            {
                return Err(errors::stale_version(
                    "Project replacement includes a dirty file",
                ));
            }
            let open_stale = stored
                .as_ref()
                .is_some_and(|f| self.editor.is_open(&f.file_id) && f.disk_text != entry.disk);
            if open_stale
                || self.editor.project_disk_text(&entry.project)?.as_deref()
                    != Some(entry.disk.as_str())
            {
                return Err(errors::stale_version(
                    "Project replacement includes a file changed on disk",
                ));
            }
            let ordinal = u32::try_from(items.len())
                .map_err(|_| errors::internal("Replacement file count exceeds the protocol"))?;
            let file = stored.unwrap_or_else(|| {
                detached_file(request, &entry.project, entry.disk.into(), self.now_ms())
            });
            matches.extend(entry.matches);
            items.push(ProjectReplacementItem {
                ordinal,
                file_id: file.file_id.clone(),
                relative_path: entry.project.relative,
                before_hash: entry.before_hash,
                after_hash: entry.after_hash,
                replaced: entry.replaced,
                applied: false,
            });
            files.push(file);
        }
        Ok((files, items, matches))
    }

    fn apply_replacement_items(&mut self, journal: &ProjectReplacement) -> Result<()> {
        let workspace = model::workspace(&self.store, &journal.workspace_id)?;
        let matcher = soyeht_editor::ContentMatcher::new(&journal.query, journal.case_sensitive)?;
        let mut changed: Vec<&str> = journal
            .items
            .iter()
            .filter(|item| item.applied)
            .map(|item| item.relative_path.as_str())
            .collect();
        for item in journal.items.iter().filter(|item| !item.applied) {
            if let Err(error) =
                self.apply_replacement_item(journal, item, &matcher, Path::new(&workspace.path))
            {
                return Err(replacement_stopped(error, &changed));
            }
            changed.push(&item.relative_path);
        }
        Ok(())
    }

    fn apply_replacement_item(
        &mut self,
        journal: &ProjectReplacement,
        item: &ProjectReplacementItem,
        matcher: &soyeht_editor::ContentMatcher,
        workspace_root: &Path,
    ) -> Result<()> {
        let mut file = self
            .store
            .editor_file(&item.file_id)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::internal("Replacement file disappeared"))?;
        if file.draft_text.is_some() || file.conflict_text.is_some() {
            return Err(errors::stale_version(
                "Project replacement file became dirty",
            ));
        }
        let base_revision = file.revision;
        let edits = if self.editor.is_open(&file.file_id) {
            soyeht_editor::replace_all(&file.disk_text, matcher, &journal.replacement)?.0
        } else {
            Vec::new()
        };
        let disk = self.editor.current_disk(workspace_root, &file)?;
        let after = self.replacement_content(journal, item, matcher, &disk)?;
        if content_hash(&disk) == item.before_hash
            && !self
                .editor
                .save_disk(workspace_root, &file, &disk, &after)?
        {
            let current = self.editor.current_disk(workspace_root, &file)?;
            if content_hash(&current) != item.after_hash {
                return Err(errors::stale_version(
                    "Project replacement file changed during write",
                ));
            }
        }
        file.revision = next_revision(file.revision)?;
        file.disk_revision = next_revision(file.disk_revision)?;
        let after = SharedText::from(after);
        file.disk_text = after.clone();
        file.updated_ms = self.now_ms();
        let version = stored_version(&file, after, journal.author.clone(), self.timestamp());
        self.checkpoint_replacement(journal, item, file, version, base_revision, &edits)
    }

    fn replacement_content(
        &self,
        journal: &ProjectReplacement,
        item: &ProjectReplacementItem,
        matcher: &soyeht_editor::ContentMatcher,
        disk: &str,
    ) -> Result<String> {
        let hash = content_hash(disk);
        if hash == item.after_hash {
            return Ok(disk.into());
        }
        if hash != item.before_hash {
            return Err(errors::stale_version(
                "Project replacement file no longer matches its plan",
            ));
        }
        let found = matcher.search(disk, Some(&journal.replacement), item.replaced as usize)?;
        let after = found
            .replacement
            .ok_or_else(|| errors::internal("Replacement plan produced no content"))?;
        if found.replaced != item.replaced as usize || content_hash(&after) != item.after_hash {
            return Err(errors::stale_version(
                "Project replacement plan no longer matches",
            ));
        }
        Ok(after)
    }

    fn checkpoint_replacement(
        &mut self,
        journal: &ProjectReplacement,
        item: &ProjectReplacementItem,
        file: EditorFile,
        version: StoredFileVersion,
        base_revision: u64,
        edits: &[TextEdit],
    ) -> Result<()> {
        let open = self.editor.is_open(&file.file_id);
        let events = if open {
            vec![(
                event::FILE_SAVED.into(),
                json!({"file":document(&file).map_err(errors::storage)?,"by":journal.author}),
            )]
        } else {
            Vec::new()
        };
        let saved = file.clone();
        let key = format!("replace:{}:{}", journal.operation_id, item.ordinal);
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-editor",
            &key,
            &item.after_hash,
            |change| {
                change.mark_file_replacement_applied(
                    &journal.operation_id,
                    item.ordinal,
                    &saved,
                    &version,
                )?;
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        self.editor
            .replace_command(file.clone(), base_revision, edits, self.now_ms())?;
        self.publish(&mutation.events)?;
        if open {
            self.track_language_file(&file);
        }
        Ok(())
    }

    fn finish_replacement(
        &mut self,
        connection: &str,
        params: &Value,
        journal: &ProjectReplacement,
    ) -> Result<Value> {
        let result = search_result(journal.matches.clone(), journal.total_replaced)?;
        let operation = journal.operation_id.clone();
        Ok(self
            .mutate(connection, method::FILE_SEARCH, params, |change| {
                change.complete_file_replacement(&operation)?;
                Ok((result, Vec::new()))
            })?
            .result)
    }

    fn finish_empty_replacement(
        &mut self,
        connection: &str,
        params: &Value,
        matches: Vec<FileSearchMatch>,
    ) -> Result<Value> {
        let result = search_result(matches, 0)?;
        Ok(self
            .mutate(connection, method::FILE_SEARCH, params, |_| {
                Ok((result, Vec::new()))
            })?
            .result)
    }

    fn replacement_identity(
        &self,
        connection: &str,
        params: &Value,
        request: &FileSearchParams,
    ) -> Result<(String, String)> {
        let client = self
            .clients
            .get(connection)
            .ok_or_else(|| errors::unauthorized("Connection not found"))?;
        if request.idempotency_key.is_empty() {
            return Err(errors::invalid("Missing idempotency key"));
        }
        let fingerprint = STANDARD.encode(crate::auth::token_hash(
            &json!([method::FILE_SEARCH, params]).to_string(),
        ));
        Ok((client.scope.clone(), fingerprint))
    }
}

fn replacement_stopped(error: errors::Error, changed: &[&str]) -> errors::Error {
    let reason = match &error {
        errors::Error::Io(_) => {
            super::project_entries::save_failure_reason(&super::save_failure::classify(&error))
                .to_owned()
        }
        _ => error.to_string(),
    };
    let message = if changed.is_empty() {
        format!("Project replacement stopped before changing any files: {reason}")
    } else {
        format!(
            "Project replacement stopped after changing {}: {reason}",
            changed.join(", ")
        )
    };
    match errors::kind(&error) {
        ErrorKind::StaleVersion => errors::stale_version(message),
        ErrorKind::DiskFull => errors::disk_full(message),
        ErrorKind::WorkspaceFolderMissing => errors::workspace_folder_missing(message),
        ErrorKind::InvalidParams => errors::invalid(message),
        _ => errors::internal(message),
    }
}

fn scan_replacement(
    request: &FileSearchParams,
    reader: &ProjectReader,
    root: &Path,
) -> Result<(Vec<PlannedFile>, HashSet<String>)> {
    let project = reader.project_files(root)?;
    let listed: HashSet<String> = project.iter().map(|file| file.relative.clone()).collect();
    let matcher = soyeht_editor::ContentMatcher::new(&request.query, request.case_sensitive)?;
    let replacement = request
        .replacement
        .as_deref()
        .ok_or_else(|| errors::internal("Replacement request lost its replacement"))?;
    let limit = search_limit(request);
    let mut total = 0usize;
    let mut planned = Vec::new();
    for project_file in project {
        let Some(disk) = reader.disk_text(&project_file)? else {
            continue;
        };
        let remaining = limit.saturating_sub(total);
        let probe = remaining.saturating_add(1);
        let found = matcher.search(&disk, Some(replacement), probe)?;
        let Some(after) = found.replacement else {
            return Err(errors::internal(
                "Replacement search produced no replacement",
            ));
        };
        if found.replaced == 0 {
            continue;
        }
        let exceeded = found.replaced > remaining
            || (found.replaced == remaining
                && matcher.byte_matches(&disk).nth(remaining).is_some());
        if exceeded {
            return Err(errors::invalid(format!(
                "Project replacement found more than {limit} matches; \
                 narrow the search and try again"
            )));
        }
        if after == disk {
            continue;
        }
        let replaced = u32::try_from(found.replaced)
            .map_err(|_| errors::internal("Replacement count exceeds the protocol"))?;
        let matches: Vec<FileSearchMatch> = found
            .matches
            .into_iter()
            .map(|found| FileSearchMatch {
                workspace_id: request.workspace_id.clone(),
                path: project_file.relative.clone(),
                range: found.range,
                preview: found.preview,
            })
            .collect();
        total = total.saturating_add(matches.len());
        planned.push(PlannedFile {
            before_hash: content_hash(&disk),
            after_hash: content_hash(&after),
            project: project_file,
            disk,
            replaced,
            matches,
        });
    }
    Ok((planned, listed))
}

fn search_project_content(
    request: &FileSearchParams,
    reader: &ProjectReader,
    files: &[super::ProjectFile],
) -> Result<Vec<FileSearchMatch>> {
    let mut items = Vec::new();
    let matcher = soyeht_editor::ContentMatcher::new(&request.query, request.case_sensitive)?;
    for file in files {
        if items.len() >= search_limit(request) {
            break;
        }
        let Some(text) = reader.text(file)? else {
            continue;
        };
        let search = matcher.search(&text, None, search_limit(request) - items.len())?;
        items.extend(search.matches.into_iter().map(|found| FileSearchMatch {
            workspace_id: request.workspace_id.clone(),
            path: file.relative.clone(),
            range: found.range,
            preview: found.preview,
        }));
    }
    Ok(items)
}

fn detached_file(
    request: &FileSearchParams,
    project: &super::ProjectFile,
    disk: SharedText,
    now_ms: i64,
) -> EditorFile {
    EditorFile {
        file_id: Uuid::new_v4().to_string(),
        pane_id: None,
        workspace_id: request.workspace_id.clone(),
        relative_path: project.relative.clone(),
        language: super::language(&project.canonical),
        revision: 0,
        disk_revision: 0,
        disk_text: disk,
        draft_text: None,
        draft_author: None,
        conflict_text: None,
        watching: false,
        updated_ms: now_ms,
    }
}

fn search_result(items: Vec<FileSearchMatch>, replaced: u32) -> Result<Value> {
    serde_json::to_value(FileSearchResult { items, replaced })
        .map_err(|_| errors::internal("File search result serialization failed"))
}

fn search_limit(request: &FileSearchParams) -> usize {
    usize::try_from(request.limit)
        .unwrap_or(soyeht_protocol::limits::EDITOR_SEARCH_RESULTS)
        .min(soyeht_protocol::limits::EDITOR_SEARCH_RESULTS)
}

fn content_hash(content: &str) -> String {
    format!("{:x}", Sha256::digest(content.as_bytes()))
}

fn search_project_paths(
    request: &FileSearchParams,
    files: &[super::ProjectFile],
) -> Result<Vec<FileSearchMatch>> {
    let paths = files
        .iter()
        .map(|file| file.relative.clone())
        .collect::<Vec<_>>();
    let matches = soyeht_editor::rank_paths(&paths, &request.query, request.limit as usize)?;
    Ok(matches
        .into_iter()
        .map(|found| FileSearchMatch {
            workspace_id: request.workspace_id.clone(),
            path: found.path.clone(),
            range: found.range,
            preview: found.path,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::test_fixture::EditorFixture;
    use super::scan_replacement;
    use crate::dispatch::Outcome;
    use serde_json::{Value, json};
    use soyeht_protocol::{ErrorKind, FileSearchParams, limits::EDITOR_SEARCH_RESULTS};
    use std::fs;
    use uuid::Uuid;

    fn replace_params(workspace_id: &str, replacement: &str, case_sensitive: bool) -> Value {
        json!({
            "workspaceId": workspace_id,
            "query": "foo",
            "replacement": replacement,
            "caseSensitive": case_sensitive,
            "limit": EDITOR_SEARCH_RESULTS,
            "idempotencyKey": Uuid::new_v4().to_string(),
        })
    }

    #[tokio::test]
    async fn project_replacement_refuses_single_file_exceeding_max_search_results() {
        // In the second one the matches up to the limit already read as the replacement.
        for (last, replacement, case_sensitive) in [("foo", "bar", true), ("FOO", "foo", false)] {
            let original = "foo\n".repeat(EDITOR_SEARCH_RESULTS) + last;
            let mut fixture = EditorFixture::new(&[("many.rs", &original)]).await;
            let workspace_id = fixture.workspace_id.clone();
            let opened = fixture.open("many.rs", false);
            let file_id = opened["file"]["fileId"].as_str().unwrap().to_owned();

            let refused = fixture
                .try_call(
                    "file.search",
                    replace_params(&workspace_id, replacement, case_sensitive),
                )
                .unwrap_err();
            assert_eq!(crate::errors::kind(&refused), ErrorKind::InvalidParams);
            assert_eq!(read(&fixture, "many.rs"), original);
            assert_eq!(
                fixture.core.editor.stored(&file_id).unwrap().disk_text,
                original
            );
        }
    }

    fn read(fixture: &EditorFixture, name: &str) -> String {
        fs::read_to_string(fixture.project().join(name)).unwrap()
    }

    fn commit_err_after(
        fixture: &mut EditorFixture,
        connection: &str,
        change: impl FnOnce(&mut EditorFixture),
    ) -> ErrorKind {
        let params = replace_params(&fixture.workspace_id, "bar", true);
        let request: FileSearchParams = serde_json::from_value(params.clone()).unwrap();
        let identity = fixture
            .core
            .replacement_identity(connection, &params, &request)
            .unwrap();
        let author = fixture.core.file_author(connection).unwrap();
        let reader = fixture.core.editor.project_reader(&fixture.workspace_id);
        let planned = scan_replacement(&request, &reader, &fixture.project()).unwrap();
        change(fixture);
        let err = fixture
            .core
            .commit_replacement(connection, &params, &request, identity, author, planned)
            .unwrap_err();
        crate::errors::kind(&err)
    }

    #[tokio::test]
    async fn project_replacement_offloads_planning_and_applies_matches() {
        let mut fixture = EditorFixture::new(&[
            (".gitignore", "ignored.rs\n"),
            ("a.rs", "foo\n"),
            ("b.rs", "baz\n"),
            ("ignored.rs", "baz\n"),
        ])
        .await;
        fs::create_dir_all(fixture.project().join(".git")).unwrap();
        let opened = fixture.open("ignored.rs", false);
        let ignored_id = opened["file"]["fileId"].as_str().unwrap().to_owned();
        let ignored = fixture.core.editor.stored_mut(&ignored_id).unwrap();
        ignored.draft_text = Some("foo draft\n".into());
        let connection = fixture.core.clients.keys().next().unwrap().clone();
        let params = replace_params(&fixture.workspace_id, "bar", true);
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": "file.search", "params": params});
        let Outcome::Offload(offload) = fixture.core.dispatch(&connection, req).unwrap() else {
            panic!("project replacement must offload planning");
        };
        let second = json!({"jsonrpc": "2.0", "id": 2, "method": "file.search",
            "params": replace_params(&fixture.workspace_id, "qux", true)});
        let Err(refused) = fixture.core.dispatch(&connection, second) else {
            panic!("a second replacement must wait for the first");
        };
        assert_eq!(crate::errors::kind(&refused), ErrorKind::StaleVersion);
        let Outcome::Reply(reply) = offload.run_inline(&mut fixture.core).unwrap() else {
            panic!("offloaded replacement must finish with a reply");
        };
        assert_eq!(reply["replaced"], 1);
        assert_eq!(read(&fixture, "a.rs"), "bar\n");
        assert_eq!(read(&fixture, "b.rs"), "baz\n");
        assert_eq!(read(&fixture, "ignored.rs"), "baz\n");
        let stored = fixture.core.editor.stored(&ignored_id).unwrap();
        assert_eq!(stored.draft_text.as_deref(), Some("foo draft\n"));
    }

    #[tokio::test]
    async fn project_replacement_refuses_file_changed_after_offloaded_plan() {
        let mut fixture = EditorFixture::new(&[("a.rs", "foo\n"), ("b.rs", "foo\n")]).await;
        let connection = fixture.core.clients.keys().next().unwrap().clone();

        let kind = commit_err_after(&mut fixture, &connection, |f| {
            fs::write(f.project().join("b.rs"), "edited\n").unwrap();
        });
        assert_eq!(kind, ErrorKind::StaleVersion);
        assert_eq!(read(&fixture, "a.rs"), "foo\n");
        assert_eq!(read(&fixture, "b.rs"), "edited\n");

        let mut file_id = String::new();
        let kind = commit_err_after(&mut fixture, &connection, |f| {
            let opened = f.open("a.rs", false);
            file_id = opened["file"]["fileId"].as_str().unwrap().to_owned();
            f.core.editor.stored_mut(&file_id).unwrap().draft_text = Some("foo draft\n".into());
        });
        assert_eq!(kind, ErrorKind::StaleVersion);
        assert_eq!(read(&fixture, "a.rs"), "foo\n");
        let stored = fixture.core.editor.stored(&file_id).unwrap();
        assert_eq!(stored.draft_text.as_deref(), Some("foo draft\n"));
    }
}
