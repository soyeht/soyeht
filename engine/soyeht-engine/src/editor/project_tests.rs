//! End-to-end engine tests for the project panel and editor tabs.

use super::test_fixture::EditorFixture;
use serde_json::{Value, json};
use std::fs;
use uuid::Uuid;

fn key() -> String {
    Uuid::new_v4().to_string()
}

fn tabs(fixture: &mut EditorFixture) -> Vec<(String, bool)> {
    let workspace_id = fixture.workspace_id.clone();
    fixture.call("editor.tabs.list", json!({"workspaceId":workspace_id}))["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tab| {
            (
                tab["path"].as_str().unwrap().to_owned(),
                tab["preview"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn pane_of(opened: &Value) -> String {
    opened["pane"]["paneId"].as_str().unwrap().to_owned()
}

fn file_of(opened: &Value) -> String {
    opened["file"]["fileId"].as_str().unwrap().to_owned()
}

fn close(fixture: &mut EditorFixture, pane_id: &str) {
    fixture.call(
        "pane.close",
        json!({"paneId":pane_id,"idempotencyKey":key()}),
    );
}

fn tab(path: &str, preview: bool) -> (String, bool) {
    (path.to_owned(), preview)
}

#[tokio::test]
async fn preview_tabs_replace_each_other_until_edited_and_tabs_keep_their_order() {
    let files = [
        ("a.rs", "a\n"),
        ("b.rs", "b\n"),
        ("c.rs", "c\n"),
        ("d.rs", "d\n"),
    ];
    let mut fixture = EditorFixture::new(&files).await;
    fixture.call("events.subscribe", json!({"since":"0"}));
    let a = fixture.open("a.rs", false);
    let b = fixture.open("b.rs", true);
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("a.rs", false), tab("b.rs", true)]
    );

    let c = fixture.open("c.rs", true);
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("a.rs", false), tab("c.rs", true)]
    );
    assert!(fixture.core.panes[&pane_of(&b)].stored.closed);
    let events = fixture.notifications().await;
    assert!(events.iter().any(|event| event["method"] == "pane.closed"
        && event["params"]["paneId"] == pane_of(&b).as_str()));
    assert!(
        events
            .iter()
            .any(|event| event["method"] == "editor.tabs_updated")
    );

    // Editing a preview makes it permanent, so the next preview opens beside it.
    fixture.type_at(&file_of(&c), 0, 1, "!");
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("a.rs", false), tab("c.rs", false)]
    );
    let d = fixture.open("d.rs", true);
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("a.rs", false), tab("c.rs", false), tab("d.rs", true)]
    );
    // Opening it for keeps (double click) pins it in place.
    assert_eq!(pane_of(&fixture.open("d.rs", false)), pane_of(&d));
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("a.rs", false), tab("c.rs", false), tab("d.rs", false)]
    );

    let workspace_id = fixture.workspace_id.clone();
    let moved = fixture.call(
        "editor.tabs.move",
        json!({"workspaceId":workspace_id,"paneId":pane_of(&d),"index":0,"idempotencyKey":key()}),
    );
    assert_eq!(moved["tabs"][0]["path"], "d.rs");
    close(&mut fixture, &pane_of(&a));
    assert_eq!(
        tabs(&mut fixture),
        vec![tab("d.rs", false), tab("c.rs", false)]
    );
}

#[tokio::test]
async fn closing_a_dirty_tab_saves_it_and_a_held_draft_survives_reopening() {
    let mut fixture = EditorFixture::new(&[("main.rs", "fn main() {}\n")]).await;
    let opened = fixture.open("main.rs", false);
    fixture.type_at(&file_of(&opened), 0, 0, "// saved on close\n");
    close(&mut fixture, &pane_of(&opened));
    assert_eq!(
        fs::read_to_string(fixture.project().join("main.rs")).unwrap(),
        "// saved on close\nfn main() {}\n"
    );

    // With autosave held, the draft stays in the database and comes back.
    fixture.pause_autosave(true);
    let reopened = fixture.open("main.rs", false);
    assert_eq!(reopened["file"]["dirty"], false);
    fixture.type_at(&file_of(&reopened), 0, 0, "x");
    close(&mut fixture, &pane_of(&reopened));
    let again = fixture.open("main.rs", false);
    assert_eq!(again["file"]["dirty"], true);
    assert!(fixture.text(&file_of(&again)).starts_with("x// saved"));
    fixture.pause_autosave(false);
    fixture.at(10_000);
    fixture.core.advance_editor().unwrap();
    assert!(
        fs::read_to_string(fixture.project().join("main.rs"))
            .unwrap()
            .starts_with("x// saved")
    );
}

#[tokio::test]
async fn rename_moves_open_buffers_drafts_and_tabs_with_the_files() {
    let mut fixture = EditorFixture::new(&[("src/a.rs", "a\n"), ("src/b.rs", "b\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    let opened = fixture.open("src/a.rs", false);
    fixture.pause_autosave(true);
    fixture.type_at(&file_of(&opened), 0, 0, "draft ");

    let renamed = fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"src","to":"lib","idempotencyKey":key()}),
    );
    assert_eq!(renamed["files"][0]["path"], "lib/a.rs");
    assert_eq!(renamed["files"][0]["dirty"], true);
    assert!(fixture.project().join("lib/b.rs").is_file());
    assert!(!fixture.project().join("src").exists());
    assert_eq!(tabs(&mut fixture), vec![tab("lib/a.rs", false)]);
    assert_eq!(fixture.read(&file_of(&opened))["file"]["path"], "lib/a.rs");

    fixture.pause_autosave(false);
    fixture.at(10_000);
    fixture.core.advance_editor().unwrap();
    assert_eq!(
        fs::read_to_string(fixture.project().join("lib/a.rs")).unwrap(),
        "draft a\n"
    );

    let file = fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"lib/a.rs","to":"lib/a.md","idempotencyKey":key()}),
    );
    assert_eq!(file["files"][0]["language"], "markdown");
    let pane = &fixture.core.panes[&pane_of(&opened)].stored.pane;
    assert_eq!(pane.name, "a.md");

    let collision = fixture.try_call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"lib/b.rs","to":"lib/a.md","idempotencyKey":key()}),
    );
    assert!(collision.is_err());
    assert_eq!(
        fs::read_to_string(fixture.project().join("lib/b.rs")).unwrap(),
        "b\n"
    );
}

#[tokio::test]
async fn create_and_delete_stay_in_the_workspace_and_close_deleted_tabs() {
    let mut fixture = EditorFixture::new(&[("notes/todo.md", "todo\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    let outside = fixture.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    soyeht_platform::fs::symlink(&outside, fixture.project().join("escape")).unwrap();

    let created = fixture.call(
        "project.entry.create",
        json!({"workspaceId":workspace_id,"path":"src/main.rs","kind":"file","idempotencyKey":key()}),
    );
    assert_eq!(created["entry"]["path"], "src/main.rs");
    assert!(fixture.project().join("src/main.rs").is_file());
    for (method, params) in [
        (
            "project.entry.create",
            json!({"workspaceId":workspace_id,"path":"../planted","kind":"file","idempotencyKey":key()}),
        ),
        (
            "project.entry.create",
            json!({"workspaceId":workspace_id,"path":"escape/planted","kind":"file","idempotencyKey":key()}),
        ),
        (
            "project.entry.rename",
            json!({"workspaceId":workspace_id,"from":"notes/todo.md","to":"escape/todo.md","idempotencyKey":key()}),
        ),
        (
            "project.entry.delete",
            json!({"workspaceId":workspace_id,"path":"../outside","permanent":true,"idempotencyKey":key()}),
        ),
        (
            "project.tree.list",
            json!({"workspaceId":workspace_id,"path":"escape"}),
        ),
    ] {
        assert!(fixture.try_call(method, params).is_err(), "{method}");
    }
    assert!(!outside.join("planted").exists());
    assert!(fixture.project().join("notes/todo.md").is_file());

    let opened = fixture.open("notes/todo.md", false);
    fixture.call(
        "project.entry.delete",
        json!({"workspaceId":workspace_id,"path":"notes","permanent":true,"idempotencyKey":key()}),
    );
    assert!(!fixture.project().join("notes").exists());
    assert!(fixture.core.panes[&pane_of(&opened)].stored.closed);
    assert!(tabs(&mut fixture).is_empty());
}

#[tokio::test]
async fn tree_lists_lazily_and_tells_the_watcher_when_a_folder_changes() {
    let mut fixture = EditorFixture::new(&[
        (".gitignore", "build/\n"),
        ("src/lib.rs", "lib\n"),
        ("build/out.o", "binary\n"),
    ])
    .await;
    fs::create_dir_all(fixture.project().join(".git")).unwrap();
    let workspace_id = fixture.workspace_id.clone();
    let root = fixture.call(
        "project.tree.list",
        json!({"workspaceId":workspace_id,"path":""}),
    );
    let names = |listing: &Value| -> Vec<String> {
        listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&root), vec!["src", ".gitignore"]);
    let all = fixture.call(
        "project.tree.list",
        json!({"workspaceId":workspace_id,"path":"","showIgnored":true}),
    );
    assert_eq!(names(&all), vec!["build", "src", ".gitignore"]);
    assert_eq!(all["entries"][0]["ignored"], true);

    // The watcher is told the folders it follows; what the operating system
    // would report is sent by the test (see `project_watch_tests`).
    let mut followed = super::project_watch_tests::Followed::attach(fixture);
    followed.watch(&["", "src"]).await;
    fs::write(followed.fixture.project().join("src/new.rs"), "").unwrap();
    followed.emit(
        notify::EventKind::Create(notify::event::CreateKind::File),
        &["src/new.rs"],
    );
    assert_eq!(
        followed.changes().await,
        vec![json!({"jsonrpc":"2.0","method":"project.tree_changed",
            "params":{"workspaceId":workspace_id,"paths":["src"]}})]
    );
}

#[tokio::test]
async fn a_deleted_workspace_folder_is_a_typed_error_not_an_io_failure() {
    let mut fixture = EditorFixture::new(&[("src/lib.rs", "lib\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    let opened = fixture.open("src/lib.rs", false);
    let file_id = file_of(&opened);
    let revision = opened["file"]["revision"].as_str().unwrap().to_owned();
    fs::remove_dir_all(fixture.project()).unwrap();

    for (method, params) in [
        (
            "project.tree.list",
            json!({"workspaceId":workspace_id,"path":""}),
        ),
        ("file.diff", json!({"fileId":file_id,"revision":revision})),
        (
            "file.open",
            json!({"workspaceId":workspace_id,"path":"src/lib.rs","preview":false,
                "idempotencyKey":key()}),
        ),
        (
            "project.tree.watch",
            json!({"workspaceId":workspace_id,"paths":["src"]}),
        ),
        (
            "file.search",
            json!({"workspaceId":workspace_id,"query":"lib","caseSensitive":true,"limit":10,
                "idempotencyKey":key()}),
        ),
        (
            "file.search",
            json!({"workspaceId":workspace_id,"query":"lib","replacement":"x",
                "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
        ),
    ] {
        let error = fixture.try_call(method, params).unwrap_err();
        assert_eq!(
            crate::errors::kind(&error),
            soyeht_protocol::ErrorKind::WorkspaceFolderMissing,
            "{method}"
        );
        // The message says what is wrong, and carries no path of this machine.
        let wire = crate::errors::wire(error);
        assert_eq!(wire.message, "The workspace folder is missing", "{method}");
    }

    // A path that is missing inside a folder that is there stays what it was.
    let mut present = EditorFixture::new(&[("a.rs", "a\n")]).await;
    let present_id = present.workspace_id.clone();
    let error = present
        .try_call(
            "project.tree.list",
            json!({"workspaceId":present_id,"path":"gone"}),
        )
        .unwrap_err();
    assert_eq!(
        crate::errors::kind(&error),
        soyeht_protocol::ErrorKind::NotFound
    );
}

#[tokio::test]
async fn stopped_project_replacement_keeps_journal_resumes_and_new_plan_drops_it() {
    use super::interfered_files::{InterferedFiles, Interference};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FailAt(AtomicUsize, AtomicUsize);
    impl Interference for FailAt {
        fn before_write(&self, _path: &std::path::Path) -> std::io::Result<()> {
            if self.0.fetch_add(1, Ordering::SeqCst) == self.1.load(Ordering::SeqCst) {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            Ok(())
        }
    }

    let port = InterferedFiles(FailAt(AtomicUsize::new(0), AtomicUsize::new(1)));
    let mut fixture =
        EditorFixture::over(&[("a.rs", "old\n"), ("b.rs", "old\n")], Box::new(port)).await;
    let workspace_id = fixture.workspace_id.clone();

    let first_params = json!({"workspaceId":workspace_id,"query":"old","replacement":"old_new",
        "caseSensitive":true,"limit":10,"idempotencyKey":key()});
    let error = fixture
        .try_call("file.search", first_params.clone())
        .unwrap_err();
    assert_eq!(
        crate::errors::kind(&error),
        soyeht_protocol::ErrorKind::DiskFull
    );
    let message = crate::errors::wire(error).message;
    assert!(
        message.contains("stopped")
            && message.contains("a.rs")
            && message.contains("the disk is full"),
        "{message}"
    );
    assert_eq!(
        fixture.core.store.active_file_replacements().unwrap().len(),
        1
    );

    // An invalid new request does not drop the kept journal.
    assert!(
        fixture
            .try_call(
                "file.search",
                json!({"workspaceId":workspace_id,"query":"old","replacement":"x",
                    "caseSensitive":true,"limit":1,"idempotencyKey":key()}),
            )
            .is_err()
    );
    assert_eq!(
        fixture.core.store.active_file_replacements().unwrap().len(),
        1
    );

    // Resending the same request resumes from the journal and never replaces a.rs twice.
    let resumed = fixture.call("file.search", first_params);
    assert_eq!(resumed["replaced"], 2);
    assert_eq!(
        fs::read_to_string(fixture.project().join("a.rs")).unwrap(),
        "old_new\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.project().join("b.rs")).unwrap(),
        "old_new\n"
    );
    assert!(
        fixture
            .core
            .store
            .active_file_replacements()
            .unwrap()
            .is_empty()
    );

    // A second stop followed by a different valid replacement drops the old journal.
    let port2 = InterferedFiles(FailAt(AtomicUsize::new(0), AtomicUsize::new(1)));
    let mut fixture2 =
        EditorFixture::over(&[("a.rs", "old\n"), ("b.rs", "old\n")], Box::new(port2)).await;
    let ws2 = fixture2.workspace_id.clone();
    assert!(
        fixture2
            .try_call(
                "file.search",
                json!({"workspaceId":ws2,"query":"old","replacement":"new",
                    "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
            )
            .is_err()
    );
    let replaced = fixture2.call(
        "file.search",
        json!({"workspaceId":ws2,"query":"old","replacement":"other",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    assert_eq!(replaced["replaced"], 1);
    assert_eq!(
        fs::read_to_string(fixture2.project().join("b.rs")).unwrap(),
        "other\n"
    );
}

#[tokio::test]
async fn detached_file_with_drifted_disk_text_plans_from_disk() {
    let mut fixture = EditorFixture::new(&[("a.rs", "old\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"old","replacement":"new",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    fs::write(fixture.project().join("a.rs"), "drifted\n").unwrap();
    let after_drift = fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"drifted","replacement":"synced",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    assert_eq!(after_drift["replaced"], 1);
    assert_eq!(
        fs::read_to_string(fixture.project().join("a.rs")).unwrap(),
        "synced\n"
    );
}

#[tokio::test]
async fn project_replacement_refuses_when_matches_exceed_limit_and_records_undo_step() {
    let mut fixture = EditorFixture::new(&[("a.rs", "foo foo\n"), ("b.rs", "foo\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    let opened = fixture.open("a.rs", false);
    let file_id = file_of(&opened);

    // A plain search is cut at the caller's limit.
    let found = fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"foo",
            "caseSensitive":true,"limit":2,"idempotencyKey":key()}),
    );
    assert_eq!(found["items"].as_array().unwrap().len(), 2);

    // A replacement with more matches than the caller's limit is refused before any file changes.
    let refused = fixture
        .try_call(
            "file.search",
            json!({"workspaceId":workspace_id,"query":"foo","replacement":"bar",
                "caseSensitive":true,"limit":2,"idempotencyKey":key()}),
        )
        .unwrap_err();
    let message = crate::errors::wire(refused).message;
    assert!(
        message.contains("2") && message.contains("narrow"),
        "{message}"
    );
    assert_eq!(fixture.text(&file_id), "foo foo\n");
    assert_eq!(
        fs::read_to_string(fixture.project().join("b.rs")).unwrap(),
        "foo\n"
    );

    let replaced = fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"foo","replacement":"bar",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    assert_eq!(replaced["replaced"], 3);
    assert_eq!(fixture.text(&file_id), "bar bar\n");

    let rev = fixture.read(&file_id)["file"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let undone = fixture.call(
        "file.undo",
        json!({"fileId":file_id,"baseRevision":rev,"idempotencyKey":key()}),
    );
    assert_eq!(undone["applied"], true);
    assert_eq!(fixture.text(&file_id), "foo foo\n");
}

#[tokio::test]
async fn symlink_parent_matches_open_file_on_rename_and_delete_while_link_itself_stays_separate() {
    let mut fixture = EditorFixture::new(&[("src/main.rs", "fn main() {}\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    soyeht_platform::fs::symlink(
        fixture.project().join("src"),
        fixture.project().join("src-link"),
    )
    .unwrap();
    let opened = fixture.open("src/main.rs", false);
    let file_id = file_of(&opened);
    fixture.pause_autosave(true);
    fixture.type_at(&file_id, 0, 0, "// draft\n");

    // Deleting through the symlinked parent sees the unsaved draft and refuses.
    let refused = fixture
        .try_call(
            "project.entry.delete",
            json!({"workspaceId":workspace_id,"path":"src-link/main.rs","permanent":true,
                "idempotencyKey":key()}),
        )
        .unwrap_err();
    assert!(refused.to_string().contains("unsaved changes"), "{refused}");
    assert!(fixture.project().join("src/main.rs").is_file());

    // Renaming through the symlinked parent moves the open tab and buffer.
    fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"src-link/main.rs","to":"src-link/lib.rs",
            "idempotencyKey":key()}),
    );
    assert_eq!(tabs(&mut fixture), vec![tab("src/lib.rs", false)]);
    assert_eq!(fixture.read(&file_id)["file"]["path"], "src/lib.rs");

    // Renaming to its own resolved path (through the symlink) changes nothing and keeps the tab.
    let same = fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"src-link/lib.rs","to":"src/lib.rs",
            "idempotencyKey":key()}),
    );
    assert_eq!(same["files"].as_array().unwrap().len(), 0);
    assert_eq!(tabs(&mut fixture), vec![tab("src/lib.rs", false)]);

    // Deleting the symlink itself removes only the link and leaves src/lib.rs open.
    fixture.call(
        "project.entry.delete",
        json!({"workspaceId":workspace_id,"path":"src-link","permanent":true,
            "idempotencyKey":key()}),
    );
    assert!(!fixture.project().join("src-link").exists());
    assert!(fixture.project().join("src/lib.rs").is_file());
    assert_eq!(tabs(&mut fixture), vec![tab("src/lib.rs", false)]);
}

#[tokio::test]
async fn rename_over_detached_row_succeeds_and_db_failure_rolls_back_disk_rename() {
    let mut fixture = EditorFixture::new(&[("a.rs", "old\n"), ("b.rs", "old\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    // Project replacement creates a detached row (pane_id NULL) for b.rs.
    fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"old","replacement":"new",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    // Renaming a detached file to itself keeps its row and history intact.
    let detached = fixture
        .core
        .store
        .editor_file_for_path(&workspace_id, "b.rs")
        .unwrap()
        .unwrap();
    fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"b.rs","to":"b.rs","idempotencyKey":key()}),
    );
    assert!(
        fixture
            .core
            .store
            .editor_file(&detached.file_id)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        fixture
            .core
            .store
            .file_history(&detached.file_id, None, 10)
            .unwrap()
            .items
            .len(),
        1
    );
    fs::remove_file(fixture.project().join("b.rs")).unwrap();

    let opened = fixture.open("a.rs", false);
    fixture.call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"a.rs","to":"b.rs","idempotencyKey":key()}),
    );
    assert!(fixture.project().join("b.rs").is_file());
    assert!(!fixture.project().join("a.rs").exists());
    assert_eq!(tabs(&mut fixture), vec![tab("b.rs", false)]);
    assert_eq!(fixture.read(&file_of(&opened))["file"]["path"], "b.rs");

    // Reusing an existing idempotency key makes the DB mutation fail; the file moves back.
    let failed = fixture.try_call(
        "project.entry.rename",
        json!({"workspaceId":workspace_id,"from":"b.rs","to":"c.rs","idempotencyKey":"workspace"}),
    );
    assert!(failed.is_err());
    assert!(fixture.project().join("b.rs").is_file());
    assert!(!fixture.project().join("c.rs").exists());
}

#[tokio::test]
async fn rejecting_one_review_hunk_allows_next_decision_while_human_draft_still_refuses() {
    use crate::ports::StorePort;
    use soyeht_protocol::{Actor, FileAuthor, Role};
    use soyeht_store::editor::EditorAgentReview;

    let baseline = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\n";
    let agent_text = "changed 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nchanged 12\n";
    let mut fixture = EditorFixture::new(&[("main.rs", agent_text)]).await;
    fixture.pause_autosave(true);
    let opened = fixture.open("main.rs", false);
    let file_id = file_of(&opened);
    let pane_id = pane_of(&opened);
    let review = EditorAgentReview {
        file_id: file_id.clone(),
        revision: 1,
        pane_id: pane_id.clone(),
        author: FileAuthor {
            actor: Actor {
                role: Role::Agent,
                client: "agent-session".into(),
                device_id: None,
                pane_id: Some(pane_id),
            },
            name: "aria".into(),
        },
        baseline_text: baseline.into(),
        updated_ms: 1_000,
    };
    StorePort::mutate(
        &mut fixture.core.store,
        "test",
        "seed-review",
        "seed-review",
        |change| {
            change.save_editor_agent_review(&review)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .unwrap();

    let hunks = fixture.core.vcs.review(agent_text, baseline).unwrap().hunks;
    assert_eq!(hunks.len(), 2);

    // Reject hunk 1 while autosave is paused (draft stays pending).
    let rejected = fixture.call(
        "editor.review.reject",
        json!({"fileId":file_id,"baseRevision":"1","hunkId":hunks[0].hunk_id,"idempotencyKey":key()}),
    );
    let rev = rejected["file"]["revision"].as_str().unwrap().to_owned();
    assert_eq!(rejected["file"]["dirty"], true);

    // Commenting and accepting hunk 2 both succeed on the review-rejection draft.
    fixture.call(
        "editor.review.comment",
        json!({"fileId":file_id,"range":{"start":{"line":11,"column":0},"end":{"line":11,"column":7}},
            "body":"check this","idempotencyKey":key()}),
    );
    let after_reject = fixture.text(&file_id);
    let next_hunks = fixture
        .core
        .vcs
        .review(&after_reject, baseline)
        .unwrap()
        .hunks;
    assert_eq!(next_hunks.len(), 1);
    fixture.call(
        "editor.review.accept",
        json!({"fileId":file_id,"baseRevision":rev,"hunkId":next_hunks[0].hunk_id,"idempotencyKey":key()}),
    );

    // A human draft advances file.revision past review.revision and is refused.
    let human_rev = fixture.read(&file_id)["file"]["revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let human_review = EditorAgentReview {
        revision: human_rev,
        ..review
    };
    StorePort::mutate(
        &mut fixture.core.store,
        "test",
        "seed-review-2",
        "seed-review-2",
        |change| {
            change.save_editor_agent_review(&human_review)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .unwrap();
    fixture.type_at(&file_id, 0, 0, "// mine\n");
    let refused = fixture
        .try_call(
            "editor.review.accept",
            json!({"fileId":file_id,"baseRevision":(human_rev + 1).to_string(),
                "hunkId":"any","idempotencyKey":key()}),
        )
        .unwrap_err();
    assert!(
        refused.to_string().contains("revision changed"),
        "{refused}"
    );
}

#[tokio::test]
async fn files_with_nul_bytes_are_refused_by_open_search_and_disk_watch() {
    let mut fixture = EditorFixture::new(&[("clean.txt", "needle\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    fs::write(fixture.project().join("nul.txt"), b"needle\0rest\n").unwrap();

    let refused = fixture
        .try_call(
            "file.open",
            json!({"workspaceId":workspace_id,"path":"nul.txt","preview":false,
                "idempotencyKey":key()}),
        )
        .unwrap_err();
    assert_eq!(
        crate::errors::kind(&refused),
        soyeht_protocol::ErrorKind::FileNotText
    );

    let found = fixture.call(
        "file.search",
        json!({"workspaceId":workspace_id,"query":"needle",
            "caseSensitive":true,"limit":10,"idempotencyKey":key()}),
    );
    let paths: Vec<_> = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["clean.txt"]);

    // An already-open file that gets a NUL byte on disk is not loaded as text and refuses saves.
    let opened = fixture.open("clean.txt", false);
    let file_id = file_of(&opened);
    fs::write(fixture.project().join("clean.txt"), b"needle\0corrupt\n").unwrap();
    fixture.at(10_000);
    fixture.core.advance_editor().unwrap();
    assert_eq!(fixture.text(&file_id), "needle\n");
    fixture.type_at(&file_id, 0, 6, "!");
    fixture.at(20_000);
    fixture.core.advance_editor().unwrap();
    assert_eq!(
        fixture.core.editor.save_failure(&file_id),
        Some(soyeht_protocol::EditorSaveFailure::Other)
    );
    assert_eq!(
        fs::read(fixture.project().join("clean.txt")).unwrap(),
        b"needle\0corrupt\n"
    );
}
