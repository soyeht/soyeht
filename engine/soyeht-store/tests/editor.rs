#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::json;
use soyeht_protocol::{
    Actor, EditorLanguage, FileAuthor, FileSearchMatch, FileVersion, Pane, PaneMode, Role,
    TextPosition, TextRange, Workspace,
};
use soyeht_store::{
    database::Store,
    domain::PaneRecord,
    editor::{
        EditorAgentReview, EditorFile, ProjectReplacement, ProjectReplacementItem,
        StoredFileVersion,
    },
};
use support::{Profile, apply_migrations, commit};

fn author(name: &str) -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::HumanLocal,
            client: "mac".into(),
            device_id: None,
            pane_id: None,
        },
        name: name.into(),
    }
}

fn agent_author(pane_id: &str, name: &str) -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::Agent,
            client: "engine".into(),
            device_id: None,
            pane_id: Some(pane_id.into()),
        },
        name: name.into(),
    }
}

fn agent_review() -> EditorAgentReview {
    EditorAgentReview {
        file_id: "file-1".into(),
        revision: 2,
        pane_id: "pane-1".into(),
        author: agent_author("pane-1", "Builder"),
        baseline_text: "fn main() {}\n".into(),
        updated_ms: 100,
    }
}

fn editor_file() -> EditorFile {
    EditorFile {
        file_id: "file-1".into(),
        pane_id: Some("pane-1".into()),
        workspace_id: "workspace-1".into(),
        relative_path: "src/main.rs".into(),
        language: EditorLanguage::Rust,
        revision: 2,
        disk_revision: 1,
        disk_text: "fn main() {}\n".into(),
        draft_text: Some("fn main() { work(); }\n".into()),
        draft_author: Some(author("Caio")),
        conflict_text: None,
        watching: true,
        updated_ms: 100,
    }
}

fn version(revision: u64, content: String) -> StoredFileVersion {
    StoredFileVersion {
        version: FileVersion {
            version_id: format!("version-{revision}"),
            file_id: "file-1".into(),
            revision: revision.to_string(),
            created_at: format!("2026-09-12T18:{:02}:00Z", revision % 60),
            author: author("Caio"),
            byte_count: content.len().to_string(),
        },
        content: content.into(),
    }
}

fn replacement(files: &[EditorFile]) -> ProjectReplacement {
    let items = files
        .iter()
        .enumerate()
        .map(|(ordinal, file)| ProjectReplacementItem {
            ordinal: ordinal as u32,
            file_id: file.file_id.clone(),
            relative_path: file.relative_path.clone(),
            before_hash: "a".repeat(64),
            after_hash: "b".repeat(64),
            replaced: 1,
            applied: false,
        })
        .collect::<Vec<_>>();
    ProjectReplacement {
        operation_id: "replace-1".into(),
        scope: "client-1".into(),
        idempotency_key: "request-1".into(),
        fingerprint: "fingerprint-1".into(),
        workspace_id: "workspace-1".into(),
        query: "before".into(),
        replacement: "after".into(),
        case_sensitive: true,
        author: author("Caio"),
        matches: files
            .iter()
            .map(|file| FileSearchMatch {
                workspace_id: "workspace-1".into(),
                path: file.relative_path.clone(),
                range: TextRange {
                    start: TextPosition { line: 0, column: 0 },
                    end: TextPosition { line: 0, column: 6 },
                },
                preview: "before".into(),
            })
            .collect(),
        total_replaced: items.len() as u32,
        created_ms: 200,
        items,
    }
}

fn seed(store: &mut Store) {
    let workspace = Workspace {
        workspace_id: "workspace-1".into(),
        name: "Editor".into(),
        path: "/tmp/editor".into(),
        layout: json!({}),
    };
    let pane = PaneRecord {
        pane: Pane {
            name: "main.rs".into(),
            phrase: "editing main.rs".into(),
            ..support::pane("pane-1", "workspace-1", PaneMode::Editor, "/tmp/editor")
        },
        closed: false,
        instance_key: "editor-pane-1".into(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    };
    commit(store, "seed", |change| {
        change.insert_workspace(&workspace)?;
        change.insert_pane(&pane)?;
        change.save_editor_file(&editor_file())?;
        Ok(())
    });
}

fn save_version(store: &mut Store, item: &StoredFileVersion) {
    let key = item.version.version_id.clone();
    store
        .mutate("test", &key, &key, |change| {
            change.record_file_version(item)?;
            Ok((json!({}), vec![]))
        })
        .unwrap();
}

#[test]
fn an_unsaved_draft_and_conflict_survive_reopen_without_losing_the_disk_base() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    let mut conflicted = editor_file();
    conflicted.revision = 3;
    conflicted.conflict_text = Some("fn changed_elsewhere() {}\n".into());
    conflicted.updated_ms = 200;
    commit(&mut store, "conflict", |change| {
        change.save_editor_file(&conflicted)
    });
    drop(store);

    let store = profile.store();
    assert_eq!(store.editor_file("file-1").unwrap(), Some(conflicted));
    assert_eq!(store.editor_files().unwrap().len(), 1);
}

#[test]
fn one_agent_review_per_file_replaces_atomically_survives_reopen_and_clears() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    let first = agent_review();
    commit(&mut store, "review-1", |change| {
        change.save_editor_agent_review(&first)
    });
    drop(store);

    let mut store = profile.store();
    assert_eq!(store.editor_agent_review("file-1").unwrap(), Some(first));
    let mut updated = agent_review();
    updated.revision = 3;
    updated.baseline_text = "fn main() { accepted(); }\n".into();
    updated.updated_ms = 200;
    commit(&mut store, "review-2", |change| {
        change.save_editor_agent_review(&updated)
    });
    assert_eq!(store.editor_agent_review("file-1").unwrap(), Some(updated));
    commit(&mut store, "review-clear", |change| {
        assert!(change.clear_editor_agent_review("file-1")?);
        assert!(!change.clear_editor_agent_review("file-1")?);
        Ok(())
    });
    assert!(store.editor_agent_review("file-1").unwrap().is_none());
}

#[test]
fn invalid_agent_review_is_rejected_before_sql() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    let mut invalid = agent_review();
    invalid.author.actor.pane_id = Some("another-pane".into());
    let result = store.mutate("test", "invalid-review", "invalid-review", |change| {
        change.save_editor_agent_review(&invalid)?;
        Ok((json!({}), vec![]))
    });
    assert!(matches!(
        result,
        Err(soyeht_store::Error::InvalidEditorAgentReview)
    ));
    assert!(store.editor_agent_review("file-1").unwrap().is_none());
}

/// Breaks the chain of pages of every long text made only of `x` in the profile's database, so
/// that a query that reads one, or walks through it to a column after it, fails.
fn break_long_texts(profile: &Profile) -> usize {
    let path = profile.0.join("soyeht.db");
    let mut bytes = std::fs::read(&path).unwrap();
    let page_size = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    let mut broken = 0;
    for page in bytes.chunks_exact_mut(page_size) {
        // A page of a long text is the number of the next page and then only text.
        let (next, text) = page.split_at_mut(4);
        if text.iter().all(|byte| *byte == b'x') {
            next.fill(0xff);
            broken += 1;
        }
    }
    std::fs::write(&path, bytes).unwrap();
    broken
}

#[test]
fn a_save_and_a_page_of_the_history_read_the_text_of_no_version() {
    let profile = Profile::new();
    let mut store = profile.store();
    let long = "x".repeat(100_000);
    seed(&mut store);
    for revision in 1..=3 {
        save_version(&mut store, &version(revision, long.clone()));
    }
    drop(store);
    assert!(break_long_texts(&profile) > 60);

    let mut store = profile.store();
    assert!(store.file_version("file-1", "version-2").is_err());
    save_version(&mut store, &version(4, "next\n".into()));
    let page = store.file_history("file-1", None, 10).unwrap();
    let sizes: Vec<_> = page.items.iter().map(|item| &*item.byte_count).collect();
    assert_eq!(sizes, ["5", "100000", "100000", "100000"]);
}

#[test]
fn history_is_newest_first_paged_exclusively_and_restores_exact_content() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    for revision in 1..=3 {
        save_version(
            &mut store,
            &version(revision, format!("revision {revision}\n")),
        );
    }

    let first = store.file_history("file-1", None, 2).unwrap();
    assert_eq!(
        first
            .items
            .iter()
            .map(|item| item.revision.as_str())
            .collect::<Vec<_>>(),
        vec!["3", "2"]
    );
    let second = store
        .file_history("file-1", first.next_cursor.as_deref(), 2)
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_eq!(second.items[0].revision, "1");
    assert_eq!(second.next_cursor, None);
    assert_eq!(
        store
            .file_version("file-1", "version-2")
            .unwrap()
            .unwrap()
            .content,
        "revision 2\n"
    );
}

#[test]
fn history_retention_enforces_both_the_count_and_byte_caps_in_the_transaction() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    for revision in 1..=202 {
        save_version(&mut store, &version(revision, format!("{revision}\n")));
    }
    let count_limited = store.file_history("file-1", None, 200).unwrap();
    assert_eq!(count_limited.items.len(), 200);
    assert_eq!(count_limited.items.last().unwrap().revision, "3");

    // The newest three stay whatever their size.
    let large = "x".repeat(27 * 1024 * 1024);
    for revision in 203..=206 {
        save_version(&mut store, &version(revision, large.clone()));
    }
    let byte_limited = store.file_history("file-1", None, 200).unwrap();
    let revisions: Vec<_> = byte_limited
        .items
        .iter()
        .map(|item| &*item.revision)
        .collect();
    assert_eq!(revisions, ["206", "205", "204"]);
}

#[test]
fn a_version_whose_revision_is_taken_gets_the_next_free_one() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    for (id, revision) in [("first", 4), ("same", 4), ("older", 2), ("later", 9)] {
        let mut item = version(revision, format!("{id}\n"));
        item.version.version_id = id.into();
        save_version(&mut store, &item);
    }
    let page = store.file_history("file-1", None, 10).unwrap();
    let revisions: Vec<_> = page
        .items
        .iter()
        .map(|item| (item.version_id.as_str(), item.revision.as_str()))
        .collect();
    assert_eq!(
        revisions,
        [
            ("later", "9"),
            ("older", "6"),
            ("same", "5"),
            ("first", "4")
        ]
    );
}

/// The file of the pane, with nothing unsaved.
fn saved_file() -> EditorFile {
    let mut file = editor_file();
    file.draft_text = None;
    file.draft_author = None;
    file
}

/// A file of the workspace that no pane shows.
fn detached_file(file_id: &str, relative_path: &str, disk_text: &str) -> EditorFile {
    EditorFile {
        file_id: file_id.into(),
        pane_id: None,
        workspace_id: "workspace-1".into(),
        relative_path: relative_path.into(),
        language: EditorLanguage::Rust,
        revision: 1,
        disk_revision: 1,
        disk_text: disk_text.into(),
        draft_text: None,
        draft_author: None,
        conflict_text: None,
        watching: false,
        updated_ms: 200,
    }
}

#[test]
fn replacement_journal_keeps_detached_history_and_closes_only_after_every_item() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    let mut open = saved_file();
    open.disk_text = "before one\n".into();
    let detached = detached_file("file-2", "src/other.rs", "before two\n");
    commit(&mut store, "clean", |change| change.save_editor_file(&open));
    let journal = replacement(&[open.clone(), detached.clone()]);
    assert_eq!(
        store
            .begin_file_replacement(&journal, &[open.clone(), detached.clone()])
            .unwrap(),
        journal
    );
    let mut busy = journal.clone();
    busy.operation_id = "replace-2".into();
    busy.idempotency_key = "request-2".into();
    busy.fingerprint = "fingerprint-2".into();
    assert!(matches!(
        store.begin_file_replacement(&busy, &[open.clone(), detached.clone()]),
        Err(soyeht_store::Error::FileReplacementBusy)
    ));
    assert_eq!(
        store
            .begin_file_replacement(&journal, &[open.clone(), detached.clone()])
            .unwrap(),
        journal
    );
    let mut conflicting = journal.clone();
    conflicting.fingerprint = "different".into();
    assert!(matches!(
        store.begin_file_replacement(&conflicting, &[open.clone(), detached.clone()]),
        Err(soyeht_store::Error::IdempotencyConflict)
    ));
    drop(store);

    finish_replacement_after_reopen(&profile, journal, open, detached);
}

fn finish_replacement_after_reopen(
    profile: &Profile,
    journal: ProjectReplacement,
    open: EditorFile,
    detached: EditorFile,
) {
    let mut store = profile.store();
    assert_eq!(
        store.active_file_replacements().unwrap(),
        vec![journal.clone()]
    );
    assert_eq!(store.editor_file("file-2").unwrap(), Some(detached.clone()));
    let mut applied_open = open;
    applied_open.revision = 3;
    applied_open.disk_revision = 2;
    applied_open.disk_text = "after one\n".into();
    applied_open.updated_ms = 300;
    let open_version = StoredFileVersion {
        version: FileVersion {
            version_id: "replace-version-1".into(),
            file_id: "file-1".into(),
            revision: "3".into(),
            created_at: "2026-09-12T21:00:00Z".into(),
            author: author("Caio"),
            byte_count: "10".into(),
        },
        content: "after one\n".into(),
    };
    store
        .mutate("replace", "first", "first", |change| {
            assert!(change.mark_file_replacement_applied(
                "replace-1",
                0,
                &applied_open,
                &open_version,
            )?);
            Ok((json!({}), vec![]))
        })
        .unwrap();
    assert!(matches!(
        store.mutate("replace", "early", "early", |change| {
            change.complete_file_replacement("replace-1")?;
            Ok((json!({}), vec![]))
        }),
        Err(soyeht_store::Error::FileReplacementIncomplete)
    ));
    let mut applied_detached = detached;
    applied_detached.revision = 2;
    applied_detached.disk_revision = 2;
    applied_detached.disk_text = "after two\n".into();
    applied_detached.updated_ms = 300;
    let detached_version = StoredFileVersion {
        version: FileVersion {
            version_id: "replace-version-2".into(),
            file_id: "file-2".into(),
            revision: "2".into(),
            created_at: "2026-09-12T21:00:00Z".into(),
            author: author("Caio"),
            byte_count: "10".into(),
        },
        content: "after two\n".into(),
    };
    store
        .mutate("replace", "second", "second", |change| {
            assert!(change.mark_file_replacement_applied(
                "replace-1",
                1,
                &applied_detached,
                &detached_version,
            )?);
            change.complete_file_replacement("replace-1")?;
            Ok((json!({}), vec![]))
        })
        .unwrap();
    assert!(store.active_file_replacements().unwrap().is_empty());
    assert_eq!(
        store.file_history("file-2", None, 10).unwrap().items[0].revision,
        "2"
    );
    assert_eq!(store.editor_files().unwrap(), vec![applied_open]);
}

#[test]
fn abandoning_a_replacement_clears_it_and_move_drops_detached_destination_rows() {
    let profile = Profile::new();
    let mut store = profile.store();
    seed(&mut store);
    let open = saved_file();
    let detached = detached_file("file-detached", "src/target.rs", "old\n");
    commit(&mut store, "clean", |change| change.save_editor_file(&open));
    let journal = replacement(&[open.clone(), detached.clone()]);
    store
        .begin_file_replacement(&journal, &[open, detached])
        .unwrap();
    commit(&mut store, "abandon", |change| {
        assert!(change.abandon_file_replacement(&journal.operation_id)?);
        assert!(!change.abandon_file_replacement(&journal.operation_id)?);
        Ok(())
    });
    assert!(store.active_file_replacements().unwrap().is_empty());

    // Moving a detached path onto itself deletes nothing and keeps its history.
    save_version(
        &mut store,
        &StoredFileVersion {
            version: FileVersion {
                version_id: "detached-v1".into(),
                file_id: "file-detached".into(),
                revision: "1".into(),
                created_at: "2026-09-12T21:00:00Z".into(),
                author: author("Caio"),
                byte_count: "4".into(),
            },
            content: "old\n".into(),
        },
    );
    commit(&mut store, "move-same", |change| {
        assert_eq!(
            change.move_editor_paths("workspace-1", "src/target.rs", "src/target.rs")?,
            0
        );
        Ok(())
    });
    assert!(store.editor_file("file-detached").unwrap().is_some());
    assert_eq!(
        store
            .file_history("file-detached", None, 10)
            .unwrap()
            .items
            .len(),
        1
    );

    // Moving src/main.rs to src/target.rs drops the detached row at src/target.rs.
    commit(&mut store, "move", |change| {
        assert_eq!(
            change.move_editor_paths("workspace-1", "src/main.rs", "src/target.rs")?,
            1
        );
        Ok(())
    });
    assert!(store.editor_file("file-detached").unwrap().is_none());
    assert_eq!(
        store.editor_file("file-1").unwrap().unwrap().relative_path,
        "src/target.rs"
    );
}

#[test]
fn migration_from_populated_v11_preserves_existing_rows_and_adds_editor_storage() {
    let profile = Profile::new();
    let connection = profile.connection();
    apply_migrations(&connection, 11);
    connection
        .execute_batch(
            r#"INSERT INTO metadata(key,value) VALUES ('db_id','v11-db'),('engine_generation','0');
               INSERT INTO workspaces(id,payload,closed) VALUES ('workspace-1','{"workspaceId":"workspace-1","name":"Editor","path":"/tmp/editor","layout":{}}',0);
               INSERT INTO panes(id,workspace_id,payload,closed,instance_key,sequence_base) VALUES ('pane-1','workspace-1','{"paneId":"pane-1","workspaceId":"workspace-1","name":"main.rs","cwd":"/tmp/editor","mode":"editor","state":"idle","source":"protocol","confidence":1.0,"phrase":"","generation":1,"cols":80,"rows":24,"record":false}',0,'editor-pane-1','0');
               INSERT INTO usage_readings(provider,observed_at_unix_sec,payload) VALUES ('codex',1,'{"provider":"codex","state":"unavailable","source":"codex_app_server","fetchedAt":"2026-09-12T18:00:00Z"}');"#,
        )
        .unwrap();
    drop(connection);

    let mut store = profile.store();
    assert!(store.usage_readings().unwrap().len() == 1);
    commit(&mut store, "editor", |change| {
        change.save_editor_file(&editor_file())
    });
    assert!(store.editor_file("file-1").unwrap().is_some());
    assert_eq!(
        store
            .connection()
            .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap(),
        soyeht_store::database::SCHEMA_VERSION
    );
}

#[test]
fn migration_from_populated_v12_preserves_open_files_and_history() {
    let profile = Profile::new();
    let connection = profile.connection();
    apply_migrations(&connection, 12);
    connection
        .execute_batch(
            r#"INSERT INTO metadata(key,value) VALUES ('db_id','v12-db'),('engine_generation','0');
               INSERT INTO workspaces(id,payload,closed) VALUES ('workspace-1','{"workspaceId":"workspace-1","name":"Editor","path":"/tmp/editor","layout":{}}',0);
               INSERT INTO panes(id,workspace_id,payload,closed,instance_key,sequence_base) VALUES ('pane-1','workspace-1','{"paneId":"pane-1","workspaceId":"workspace-1","name":"main.rs","cwd":"/tmp/editor","mode":"editor","state":"idle","source":"protocol","confidence":1.0,"phrase":"","generation":1,"cols":80,"rows":24,"record":false}',0,'editor-pane-1','0');"#,
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO editor_files VALUES ('file-1','pane-1','workspace-1','src/main.rs','rust',2,2,?1,NULL,NULL,NULL,1,200)",
            ["saved\n"],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO editor_file_versions(version_id,file_id,revision,created_at,author,content,byte_count) VALUES ('version-2','file-1',2,'2026-09-12T21:00:00Z',?1,?2,6)",
            [r#"{"actor":{"role":"human_local","client":"mac"},"name":"Caio"}"#, "saved\n"],
        )
        .unwrap();
    drop(connection);

    let mut store = profile.store();
    let file = store.editor_file("file-1").unwrap().unwrap();
    assert_eq!(file.pane_id.as_deref(), Some("pane-1"));
    assert_eq!(file.disk_text, "saved\n");
    assert_eq!(
        store
            .file_version("file-1", "version-2")
            .unwrap()
            .unwrap()
            .content,
        "saved\n"
    );
    save_version(&mut store, &version(3, "next\n".into()));
    assert_eq!(
        store.file_history("file-1", None, 10).unwrap().items.len(),
        2
    );
    assert_eq!(
        store
            .connection()
            .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap(),
        soyeht_store::database::SCHEMA_VERSION
    );
}

#[test]
fn migration_from_populated_v14_preserves_files_and_adds_agent_reviews() {
    let profile = Profile::new();
    let connection = profile.connection();
    apply_migrations(&connection, 14);
    connection
        .execute_batch(
            r#"INSERT INTO metadata(key,value) VALUES ('db_id','v14-db'),('engine_generation','0');
               INSERT INTO workspaces(id,payload,closed) VALUES ('workspace-1','{"workspaceId":"workspace-1","name":"Editor","path":"/tmp/editor","layout":{}}',0);
               INSERT INTO panes(id,workspace_id,payload,closed,instance_key,sequence_base) VALUES ('pane-1','workspace-1','{"paneId":"pane-1","workspaceId":"workspace-1","name":"main.rs","cwd":"/tmp/editor","mode":"editor","state":"idle","source":"protocol","confidence":1.0,"phrase":"","generation":1,"cols":80,"rows":24,"record":false}',0,'editor-pane-1','0');"#,
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO editor_files(file_id,pane_id,workspace_id,relative_path,language,revision,disk_revision,disk_text,draft_text,draft_author,conflict_text,watching,updated_ms) VALUES ('file-1','pane-1','workspace-1','src/main.rs','rust',2,2,?1,NULL,NULL,NULL,1,200)",
            ["saved\n"],
        )
        .unwrap();
    drop(connection);

    let mut store = profile.store();
    assert_eq!(
        store.editor_file("file-1").unwrap().unwrap().disk_text,
        "saved\n"
    );
    let review = agent_review();
    commit(&mut store, "review", |change| {
        change.save_editor_agent_review(&review)
    });
    assert_eq!(store.editor_agent_review("file-1").unwrap(), Some(review));
    assert_eq!(
        store
            .connection()
            .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap(),
        soyeht_store::database::SCHEMA_VERSION
    );
}
