//! A slow disk must not stall the engine (ADR 0079, ADR 0095). Terminal output is flushed to
//! the pane's segment file before the supervisor may drop it. On a busy machine one flush takes
//! seconds (a full flush of the drive on macOS), and the tick used to wait for it with the Core
//! lock held, so output of every pane and every request on every connection waited too.
//! The editor's autosave writes, flushes and renames a file the same way, and used to do it
//! with the lock held too. In these tests the disk of the test engine does not answer until the
//! test lets it (`test-hold-disk`), which is the slowest a disk can be: whatever the engine still
//! does meanwhile, it does without waiting for the disk.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::{Value, json};
use soyeht_platform::testing::Held;
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use support::{Client, Rig, Ticker, wait_until};

/// An engine whose disk a test can hold.
fn rig() -> Rig {
    Rig::with_environment(&[("SOYEHT_TEST_HELD_DISK", "1")])
}

/// From now on the disk does not answer, until this is dropped.
fn hold_disk(rig: &Rig) -> Held {
    Held::at(rig.path.join("test-hold-disk")).unwrap()
}

/// A loop that prints in a pane of its own.
fn ticker(rig: &Rig) -> Ticker {
    let mut client = rig.client();
    let (_, pane) = client.create(rig);
    Ticker::start(rig, &mut client, &pane)
}

/// A folder with `note.txt` holding "one\n", opened as a workspace by `editor`.
fn open_note(rig: &Rig, editor: &mut Client, name: &str) -> (std::path::PathBuf, Value) {
    let folder = rig.path.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("note.txt"), "one\n").unwrap();
    let workspace = editor.add_workspace(&folder, name);
    (folder, editor.open_file(&workspace, "note.txt"))
}

/// Types `text` at the end of the first line; returns the reply, whose revision the next
/// edit needs.
fn type_after(editor: &mut Client, opened: &Value, column: u32, text: &str) -> Value {
    editor.call(
        "file.write",
        json!({
            "fileId":opened["file"]["fileId"],"baseRevision":opened["file"]["revision"],
            "author":{"actor":{"role":"human_local","client":"runtime-test"},"name":"you"},
            "edits":[{"range":{"start":{"line":0,"column":column},"end":{"line":0,"column":column}},"text":text}],
            "idempotencyKey":format!("slow-{column}")
        }),
    )
}

fn wait_for_text(path: &std::path::Path, text: &str) {
    wait_until("the save reaches the disk", || {
        fs::read_to_string(path).unwrap() == text
    });
}

#[test]
fn a_slow_disk_does_not_stall_terminal_output_or_requests() {
    let rig = rig();
    let ticker = ticker(&rig);
    let mut prober = rig.client();

    let disk = hold_disk(&rig);
    wait_until("a flush of the output", || disk.reached("flush"));
    ticker.assert_flowing(&mut prober);
    drop(disk);
    ticker.finish();
}

/// The tick used to wait for the save of an edited file with the Core lock held (ADR 0097).
#[test]
fn a_slow_autosave_does_not_stall_terminal_output_or_requests() {
    let rig = rig();
    let mut editor = rig.client();
    let (folder, opened) = open_note(&rig, &mut editor, "autosave-folder");
    let ticker = ticker(&rig);

    let disk = hold_disk(&rig);
    type_after(&mut editor, &opened, 3, " two");
    wait_until("the autosave", || disk.reached("save"));
    ticker.assert_flowing(&mut editor);
    drop(disk);
    ticker.finish();

    wait_for_text(&folder.join("note.txt"), "one two\n");
}

/// The delete of a folder whose text is still being saved, and a file made in it right behind, on one
/// connection. The file is refused or made after the delete: it never goes with the folder.
#[test]
fn a_file_made_behind_a_delete_that_waits_for_a_save_is_not_lost() {
    let rig = rig();
    let mut editor = rig.client();
    let project = rig.path.join("project");
    fs::create_dir_all(project.join("big")).unwrap();
    fs::write(project.join("big/note.txt"), "one\n").unwrap();
    let workspace = editor.add_workspace(&project, "delete-then-create");
    let opened = editor.open_file(&workspace, "big/note.txt");

    let disk = hold_disk(&rig);
    type_after(&mut editor, &opened, 3, " two");
    let delete = editor.send(
        "project.entry.delete",
        json!({"workspaceId":workspace,"path":"big","permanent":true,"idempotencyKey":"delete"}),
    );
    let create = editor.send(
        "project.entry.create",
        json!({"workspaceId":workspace,"path":"big/new.txt","kind":"file",
            "idempotencyKey":"create"}),
    );
    // The delete starts the save of what was typed and waits for it; then the disk answers.
    wait_until("the save", || disk.reached("save"));
    drop(disk);
    let (deleted, created) = (editor.wait(delete), editor.wait(create));

    let refused = created["error"]["data"]["kind"] == "stale_version";
    assert!(
        refused || project.join("big/new.txt").exists(),
        "the file went with the folder: {deleted} {created}"
    );
}

/// How long a rename waits for a save in flight before it is refused, as in `editor/disk_effects.rs`.
const SETTLE_WAIT: Duration = Duration::from_millis(1500);

/// A rename that meets a save in flight waits for it, but off the lock: the person who renamed
/// waits, nobody else does (ADR 0097). It used to sleep under the Core lock. The disk is held for
/// longer than the rename waits, so the last `SETTLE_WAIT` before its answer are all wait, and a
/// request sent in them is answered in them only when the lock is free.
#[test]
fn a_rename_during_a_slow_save_waits_without_stalling_the_engine() {
    let rig = rig();
    let mut editor = rig.client();
    let mut prober = rig.client();
    let (folder, opened) = open_note(&rig, &mut editor, "rename-folder");
    let rename = |key: &str| {
        json!({"workspaceId":opened["file"]["workspaceId"],"from":"note.txt","to":"moved.txt",
            "idempotencyKey":key})
    };

    let disk = hold_disk(&rig);
    type_after(&mut editor, &opened, 3, " two");
    wait_until("the autosave", || disk.reached("save"));
    let first = rename("during the save");
    let renaming = thread::spawn(move || {
        let reply = editor.request("project.entry.rename", first);
        (reply, Instant::now(), editor)
    });
    let mut answered = Vec::new();
    while !renaming.is_finished() {
        let sent = Instant::now();
        prober.call("engine.status", json!({}));
        answered.push((sent, Instant::now()));
        thread::sleep(Duration::from_millis(10));
    }
    let (refused, ended, mut editor) = renaming.join().unwrap();
    let meanwhile = answered
        .iter()
        .filter(|(sent, received)| ended - *sent < SETTLE_WAIT && *received < ended)
        .count();
    assert!(meanwhile >= 3, "the rename waited with the Core lock held");
    assert_eq!(refused["error"]["data"]["kind"], "stale_version");
    assert!(!folder.join("moved.txt").exists(), "nothing moved");

    drop(disk);
    wait_for_text(&folder.join("note.txt"), "one two\n");
    editor.call("project.entry.rename", rename("after the save"));
    assert!(!folder.join("note.txt").exists(), "nothing was recreated");
    wait_for_text(&folder.join("moved.txt"), "one two\n");
}

/// A tab closed while its save is in flight is finished by a second save, which waits for the
/// disk too. That save used to run under the lock.
#[test]
fn closing_a_tab_during_a_slow_save_finishes_it_without_stalling_the_engine() {
    let rig = rig();
    let mut editor = rig.client();
    let mut prober = rig.client();
    let (folder, opened) = open_note(&rig, &mut editor, "close-folder");
    let pane = opened["file"]["paneId"].clone();
    let ticker = ticker(&rig);

    let disk = hold_disk(&rig);
    let first = type_after(&mut editor, &opened, 3, " two");
    wait_until("the autosave", || disk.reached("save"));
    // Typed after the save began, then the tab is closed.
    type_after(&mut editor, &first, 7, " three");
    editor.call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"close-during-save"}),
    );
    ticker.assert_flowing(&mut prober);
    drop(disk);
    ticker.finish();

    wait_for_text(&folder.join("note.txt"), "one two three\n");
}
