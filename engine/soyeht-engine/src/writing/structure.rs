use super::documents::{public_document, require_revision};
use crate::{core::Core, dispatch::Outcome, errors, errors::Result, offload::Offload};
use serde_json::Value;
use soyeht_protocol::{
    ScreenplayScene, WritingKind, WritingSectionListParams, WritingSectionListResult,
    WritingStructureParams, WritingStructureResult, limits, method,
};
use soyeht_store::{editor::EditorFile, writing::WritingDocumentRecord};
use soyeht_writing::SectionEntryInput;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const SECTION_LIST_TIMEOUT: Duration = Duration::from_secs(5);
const STRUCTURE_TIMEOUT: Duration = Duration::from_secs(5);

struct PreparedWritingSectionList {
    request: WritingSectionListParams,
    workspace_root: PathBuf,
}

struct ScannedWritingSectionList {
    request: WritingSectionListParams,
    files: Vec<crate::editor::ProjectFile>,
}

impl PreparedWritingSectionList {
    fn scan(self) -> Result<ScannedWritingSectionList> {
        let workspace_root = soyeht_platform::fs::canonicalize(&self.workspace_root)
            .map_err(errors::workspace_root)?;
        let folder = soyeht_writing::folder_for(&self.request.section);
        let section_root = match soyeht_platform::fs::canonicalize(&workspace_root.join(folder)) {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ScannedWritingSectionList {
                    request: self.request,
                    files: Vec::new(),
                });
            }
            Err(error) => return Err(errors::io(error)),
        };
        if !section_root.starts_with(&workspace_root) {
            return Err(errors::invalid(
                "Writing section folder must stay within the workspace",
            ));
        }
        let mut files =
            crate::editor::enumerate_project_files(&section_root).map_err(errors::io)?;
        for file in &mut files {
            file.relative = format!("{folder}/{}", file.relative);
        }
        files.retain(|file| {
            soyeht_writing::is_section_document(&self.request.section, &file.relative)
        });
        Ok(ScannedWritingSectionList {
            request: self.request,
            files,
        })
    }
}

impl ScannedWritingSectionList {
    fn finish(self, core: &Core) -> Result<Value> {
        let mut inputs = Vec::new();
        for file in self.files {
            let opened = core
                .store
                .editor_file_for_path(&self.request.workspace_id, &file.relative)
                .map_err(errors::storage)?;
            inputs.push(SectionEntryInput {
                path: file.relative.clone(),
                title: title(&file.relative),
                file_id: opened.map(|item| item.file_id),
                modified_at: timestamp(file.modified_ms),
                byte_count: file.byte_count,
            });
            if inputs.len() > limits::WRITING_SECTION_ENTRIES {
                return Err(errors::Error::Writing(soyeht_writing::Error::SectionLimit));
            }
        }
        let entries = soyeht_writing::section_entries(self.request.section, inputs)?;
        let start = cursor_start(&entries, self.request.cursor.as_deref())?;
        let limit = self.request.limit as usize;
        let end = start.saturating_add(limit).min(entries.len());
        let page = entries[start..end].to_vec();
        let next_cursor = (end < entries.len())
            .then(|| page.last().map(|entry| entry.path.clone()))
            .flatten();
        serde_json::to_value(WritingSectionListResult {
            entries: page,
            next_cursor,
        })
        .map_err(|_| errors::internal("Writing section list cannot be encoded"))
    }
}

impl Core {
    /// Walks the section folder off the Core lock, then pages it under it.
    pub(crate) fn writing_section_list(&self, params: &Value) -> Result<Outcome> {
        let request: WritingSectionListParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid writing section list parameters"))?;
        if request.limit == 0 || request.limit as usize > limits::WRITING_SECTION_ENTRIES {
            return Err(errors::invalid("Invalid writing section page limit"));
        }
        let workspace = crate::model::workspace(&self.store, &request.workspace_id)?;
        let prepared = PreparedWritingSectionList {
            request,
            workspace_root: workspace.path.into(),
        };
        Ok(Outcome::Offload(Offload::new(
            "Writing section listing timed out",
            SECTION_LIST_TIMEOUT,
            move || prepared.scan(),
            |core, scanned| scanned?.finish(core).map(Outcome::Reply),
        )))
    }

    /// Counts the words and reads the elements of a document off the Core lock: both grow with
    /// the document, and a client asks again while a person types (ADR 0079).
    pub(crate) fn writing_structure(&self, connection: &str, params: &Value) -> Result<Outcome> {
        let request: WritingStructureParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid writing structure parameters"))?;
        let file = self.editor.stored(&request.file_id)?.clone();
        let author = self.file_author(connection)?;
        super::variants::authorize_agent_workspace(self, &author, &file.workspace_id)?;
        require_revision(&request.revision, file.revision)?;
        let record = self.writing_record(&file.file_id)?;
        let hooks = Arc::clone(&self.hooks);
        let (connection, params) = (connection.to_owned(), params.clone());
        Ok(Outcome::Offload(Offload::new(
            "Writing structure timed out",
            STRUCTURE_TIMEOUT,
            move || {
                hooks.before_disk_work(method::WRITING_STRUCTURE);
                Ok((structure_result(&file, &record)?, file, record))
            },
            move |core, counted| {
                let (result, file, record) = counted?;
                // What changed meanwhile was sent to the clients already, and an older answer must
                // not follow it. Asked again, a new text is refused as any stale revision is, and
                // a change that left the text alone is in the answer.
                if *core.editor.stored(&file.file_id)? != file
                    || core.writing_record(&file.file_id)? != record
                {
                    return core.writing_structure(&connection, &params);
                }
                Ok(Outcome::Reply(result))
            },
        )))
    }
}

/// The answer of `writing.structure` for one state of a document.
fn structure_result(file: &EditorFile, record: &WritingDocumentRecord) -> Result<Value> {
    let text = file.draft_text.as_deref().unwrap_or(&file.disk_text);
    let (slides, mut scenes, elements) = structure(&record.kind, text)?;
    decorate_scenes(&mut scenes, &record.sidecar);
    let scene_ids: Vec<String> = scenes.iter().map(|scene| scene.scene_id.clone()).collect();
    let beats = soyeht_writing::visible_beats(&record.sidecar.beat_cards, &scene_ids);
    let variants = if record.kind == WritingKind::Screenplay {
        super::variants::visible_variants(&elements, text, &record.sidecar.line_variants)
    } else {
        record.sidecar.line_variants.clone()
    };
    serde_json::to_value(WritingStructureResult {
        document: public_document(file, record)?,
        slides,
        scenes,
        elements,
        variants,
        beats,
        word_count: word_count(text),
        truncated: false,
    })
    .map_err(|_| errors::internal("Writing structure cannot be encoded"))
}

fn word_count(text: &str) -> u32 {
    u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX)
}

fn structure(
    kind: &WritingKind,
    text: &str,
) -> Result<(
    Vec<soyeht_protocol::WritingSlide>,
    Vec<ScreenplayScene>,
    Vec<soyeht_protocol::ScreenplayElement>,
)> {
    match kind {
        WritingKind::Text => Ok((Vec::new(), Vec::new(), Vec::new())),
        WritingKind::Presentation => Ok((
            soyeht_writing::segment_slides(text)?,
            Vec::new(),
            Vec::new(),
        )),
        WritingKind::Screenplay => {
            let screenplay = soyeht_writing::parse_screenplay(text)?;
            Ok((Vec::new(), screenplay.scenes, screenplay.elements))
        }
    }
}

fn decorate_scenes(
    scenes: &mut [ScreenplayScene],
    sidecar: &soyeht_store::writing::WritingSidecar,
) {
    for scene in scenes {
        if let Some(annotation) = sidecar
            .scene_annotations
            .iter()
            .find(|item| item.scene_id == scene.scene_id)
        {
            scene
                .reference_image
                .clone_from(&annotation.reference_image);
            scene.caption.clone_from(&annotation.caption);
            scene.prompt_idea.clone_from(&annotation.prompt_idea);
        }
        scene.linked_beat_ids = sidecar
            .beat_cards
            .iter()
            .filter(|beat| beat.scene_id.as_deref() == Some(scene.scene_id.as_str()))
            .map(|beat| beat.beat_id.clone())
            .collect();
    }
}

fn cursor_start(
    entries: &[soyeht_protocol::WritingSectionEntry],
    cursor: Option<&str>,
) -> Result<usize> {
    let Some(cursor) = cursor else {
        return Ok(0);
    };
    entries
        .iter()
        .position(|entry| entry.path == cursor)
        .map(|index| index + 1)
        .ok_or_else(|| errors::invalid("Writing section cursor is invalid"))
}

fn title(path: &str) -> String {
    let parsed = Path::new(path);
    let stem = parsed
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(path)
        .replace(['-', '_'], " ");
    if !stem.trim().is_empty() && stem.len() <= limits::WRITING_TITLE_BYTES {
        return stem;
    }
    let name = parsed
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(path);
    name[..name.floor_char_boundary(limits::WRITING_TITLE_BYTES)].to_owned()
}

fn timestamp(value: i64) -> String {
    chrono::DateTime::from_timestamp_millis(value)
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_platform::testing::{allow_owner, deny_everyone};
    use soyeht_protocol::WritingSection;
    use std::fs;

    struct Fixture {
        root: PathBuf,
        protected: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "soyeht-writing-section-scope-{}",
                uuid::Uuid::new_v4()
            ));
            let protected = root.join("Pictures/Photos Library.photoslibrary");
            fs::create_dir_all(root.join("Writing/Texts/Research")).unwrap();
            fs::create_dir_all(&protected).unwrap();
            fs::write(root.join("Writing/Texts/Research/notes.md"), "# Notes\n").unwrap();
            fs::write(protected.join("private.md"), "private\n").unwrap();
            deny_everyone(&protected).unwrap();
            Self { root, protected }
        }

        fn prepared(&self, section: WritingSection) -> PreparedWritingSectionList {
            PreparedWritingSectionList {
                request: WritingSectionListParams {
                    workspace_id: "workspace".into(),
                    section,
                    cursor: None,
                    limit: 50,
                },
                workspace_root: self.root.clone(),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            allow_owner(&self.protected).unwrap();
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn section_scan_never_visits_a_protected_workspace_sibling() {
        let fixture = Fixture::new();
        let scanned = fixture.prepared(WritingSection::Texts).scan().unwrap();
        assert_eq!(scanned.files.len(), 1);
        assert_eq!(scanned.files[0].relative, "Writing/Texts/Research/notes.md");
    }

    #[test]
    fn missing_section_folder_is_an_empty_page() {
        let fixture = Fixture::new();
        let scanned = fixture
            .prepared(WritingSection::Screenplays)
            .scan()
            .unwrap();
        assert!(scanned.files.is_empty());
    }

    #[test]
    fn a_deleted_workspace_folder_is_a_typed_error() {
        let fixture = Fixture::new();
        let mut prepared = fixture.prepared(WritingSection::Texts);
        prepared.workspace_root = fixture.root.join("gone");
        let error = match prepared.scan() {
            Ok(_) => panic!("a missing workspace folder must fail"),
            Err(error) => error,
        };
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::WorkspaceFolderMissing
        );
    }

    fn open_doc(
        core: &mut crate::core::Core,
        conn: &str,
        path: &str,
        kind: &str,
        key: &str,
    ) -> Value {
        let req = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "writing.document.open",
            "params": {
                "workspaceId": "workspace", "path": path, "kind": kind, "idempotencyKey": key
            }
        });
        let Outcome::Reply(reply) = core.dispatch_inline(conn, req).unwrap() else {
            panic!("expected reply");
        };
        reply
    }

    #[test]
    fn writing_preferences_raises_sidecar_revision_without_refusing_actions() {
        let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
        let (conn, _rx) = crate::test_panes::handshaken_connection(&mut core);
        fs::create_dir_all(root.join("Writing/Texts")).unwrap();
        fs::write(root.join("Writing/Texts/note.md"), "hello\n").unwrap();
        let opened = open_doc(&mut core, &conn, "Writing/Texts/note.md", "text", "open-1");
        let file_id = opened["document"]["file"]["fileId"].as_str().unwrap();
        let rev = opened["document"]["file"]["revision"].as_str().unwrap();
        assert_eq!(opened["document"]["sidecarRevision"], "0");

        let structure_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "writing.structure",
            "params": {"fileId": file_id, "revision": rev}
        });
        let Outcome::Offload(in_flight) = core.dispatch(&conn, structure_req).unwrap() else {
            panic!("expected offload");
        };

        let prefs = serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "writing.preferences.set",
            "params": {
                "fileId": file_id, "baseRevision": rev, "font": "sans",
                "focusMode": true, "fullWidth": true, "idempotencyKey": "pref-1"
            }
        });
        let Outcome::Reply(reply) = core.dispatch_inline(&conn, prefs).unwrap() else {
            panic!("expected prefs reply");
        };
        assert_eq!(reply["document"]["sidecarRevision"], "1");

        let Outcome::Reply(structure) = in_flight.run_inline(&mut core).unwrap() else {
            panic!("expected structure reply");
        };
        assert_eq!(structure["document"]["sidecarRevision"], "1");
        assert_eq!(structure["document"]["font"], "sans");

        let format = serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "writing.format",
            "params": {
                "fileId": file_id, "baseRevision": rev, "kind": "bold",
                "range": {"start": {"line": 0, "column": 0}, "end": {"line": 0, "column": 5}},
                "idempotencyKey": "fmt-1"
            }
        });
        assert!(matches!(
            core.dispatch_inline(&conn, format).unwrap(),
            Outcome::Reply(_)
        ));
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn listed_blank_and_long_named_files_can_be_opened() {
        let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
        let (conn, _rx) = crate::test_panes::handshaken_connection(&mut core);
        let texts = root.join("Writing/Texts");
        fs::create_dir_all(&texts).unwrap();
        let blank_path = "Writing/Texts/   .md";
        fs::write(texts.join("   .md"), "blank\n").unwrap();

        let list_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "writing.section.list",
            "params": {"workspaceId": "workspace", "section": "texts", "limit": 50}
        });
        let Outcome::Offload(list) = core.dispatch(&conn, list_req).unwrap() else {
            panic!("expected section list offload");
        };
        let Outcome::Reply(listed) = list.run_inline(&mut core).unwrap() else {
            panic!("expected section list reply");
        };
        let paths: Vec<&str> = listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["path"].as_str().unwrap())
            .collect();
        assert!(paths.contains(&blank_path));
        let _ = open_doc(&mut core, &conn, blank_path, "text", "open-blank");

        let long_path = format!(
            "Writing/Texts/{}.md",
            "a".repeat(limits::WRITING_TITLE_BYTES + 1)
        );
        assert!(soyeht_writing::is_section_document(
            &WritingSection::Texts,
            &long_path
        ));
        assert!(
            soyeht_writing::section_entries(
                WritingSection::Texts,
                vec![SectionEntryInput {
                    path: long_path.clone(),
                    title: title(&long_path),
                    file_id: None,
                    modified_at: "1970-01-01T00:00:00.000Z".into(),
                    byte_count: 0,
                }],
            )
            .is_ok()
        );
        assert!(
            super::super::documents::validate_writing_path(
                &long_path,
                &WritingKind::Text,
                &WritingSection::Texts,
            )
            .is_ok()
        );

        let bad = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "writing.document.open",
            "params": {
                "workspaceId": "workspace", "path": "Writing/Texts/../bad.md",
                "kind": "text", "idempotencyKey": "open-bad"
            }
        });
        assert!(core.dispatch_inline(&conn, bad).is_err());
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn screenplay_variants_reattach_after_reverting_to_saved_alternate() {
        let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
        let (conn, _rx) = crate::test_panes::handshaken_connection(&mut core);
        fs::create_dir_all(root.join("Writing/Screenplays")).unwrap();
        let path = "Writing/Screenplays/scene.fountain";
        fs::write(root.join(path), "INT. ROOM - DAY\n\nALICE\nHello there.\n").unwrap();
        let opened = open_doc(&mut core, &conn, path, "screenplay", "open-sp");
        let file_id = opened["document"]["file"]["fileId"].as_str().unwrap();
        let rev = opened["document"]["file"]["revision"].as_str().unwrap();
        let author = core.file_author(&conn).unwrap();
        let mut set = soyeht_writing::VariantSet::new(
            "element-3".into(),
            3,
            "Hello there.".into(),
            author.clone(),
            "v-orig".into(),
        )
        .unwrap();
        set.add(soyeht_protocol::WritingVariant {
            variant_id: "v-alt".into(),
            text: "Hi there.".into(),
            author: author.clone(),
        })
        .unwrap();
        set.select("v-alt").unwrap();
        let mut record = core.writing_record(file_id).unwrap();
        let expected = record.sidecar_revision;
        record.sidecar_revision = expected + 1;
        record.sidecar.line_variants = vec![set.public()];
        let seed_params = serde_json::json!({"idempotencyKey": "seed-variants"});
        core.mutate(&conn, "test.seed", &seed_params, |change| {
            change.advance_writing_sidecar(expected, &record, &author, record.updated_ms)?;
            Ok((serde_json::json!({}), Vec::new()))
        })
        .unwrap();

        let struct_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "writing.structure",
            "params": {"fileId": file_id, "revision": rev}
        });
        let Outcome::Offload(job) = core.dispatch(&conn, struct_req).unwrap() else {
            panic!("expected structure offload");
        };
        let Outcome::Reply(structure) = job.run_inline(&mut core).unwrap() else {
            panic!("expected structure reply");
        };
        assert_eq!(structure["variants"][0]["selectedIndex"], 0);
        assert_eq!(
            structure["variants"][0]["alternates"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let select_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "writing.variant.select",
            "params": {
                "fileId": file_id, "baseRevision": rev, "lineId": "element-3",
                "variantId": "v-alt", "idempotencyKey": "sel-1"
            }
        });
        let Outcome::Reply(selected) = core.dispatch_inline(&conn, select_req).unwrap() else {
            panic!("expected variant select reply");
        };
        assert_eq!(selected["variants"]["selectedIndex"], 1);
        assert_eq!(
            selected["variants"]["alternates"].as_array().unwrap().len(),
            2
        );

        let next_rev: u64 = selected["document"]["file"]["revision"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let edit = soyeht_protocol::TextEdit {
            range: soyeht_protocol::TextRange {
                start: soyeht_protocol::TextPosition { line: 3, column: 0 },
                end: soyeht_protocol::TextPosition { line: 3, column: 9 },
            },
            text: "Unrelated.".into(),
        };
        let prepared = core
            .editor
            .prepare_edit(file_id, next_rev, &[edit], author, core.now_ms())
            .unwrap();
        let edited_rev = prepared.file.revision.to_string();
        core.editor.commit_edit(prepared);

        let stale_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "writing.variant.select",
            "params": {
                "fileId": file_id, "baseRevision": edited_rev, "lineId": "element-3",
                "variantId": "v-orig", "idempotencyKey": "sel-2"
            }
        });
        let err = core.dispatch_inline(&conn, stale_req).err().unwrap();
        assert_eq!(errors::kind(&err), soyeht_protocol::ErrorKind::StaleVersion);
        crate::test_paths::remove_after(core, root);
    }
}
