use super::*;

/// The first line of one text of the file: its draft, its disk text or a version of its history.
fn first_line(client: &mut Client, file_id: &str, source: Value) -> String {
    let mut params = json!({"fileId":file_id,"fromLine":0,"lineCount":1});
    params
        .as_object_mut()
        .unwrap()
        .extend(source.as_object().unwrap().clone());
    let line = &client.call("file.read", params)["lines"][0];
    line["text"].as_str().unwrap().to_owned()
}

/// Whose text and which first line each version of the file holds, newest first.
fn history(client: &mut Client, file_id: &str) -> Vec<(String, String)> {
    let page = client.call("file.history", json!({"fileId":file_id,"limit":50}));
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| {
            let source = json!({"source":"history","versionId":version["versionId"]});
            let text = first_line(client, file_id, source);
            let author = version["author"]["name"].as_str().unwrap().to_owned();
            (author, text)
        })
        .collect()
}

/// Types `text` at the start of the file, at `revision`.
fn type_at_start(client: &mut Client, file_id: &str, revision: &str, text: &str) {
    let start = json!({"line":0,"column":0});
    client.call(
        "file.write",
        json!({
            "fileId":file_id,"baseRevision":revision,"author":local_file_author(),
            "edits":[{"range":{"start":start,"end":start},"text":text}],
            "idempotencyKey":format!("type-at-{revision}")
        }),
    );
}

/// Another program writes `outside` while the engine does not look, and the person types `text`
/// over what they see: the save of that draft finds the conflict.
fn type_over_an_outside_write(
    client: &mut Client,
    (file_id, path): (&str, &Path),
    (revision, text): (&str, &str),
    outside: &str,
) {
    client.call(
        "file.watch",
        json!({"fileId":file_id,"watch":false,"idempotencyKey":format!("unwatch-{revision}")}),
    );
    fs::write(path, outside).unwrap();
    type_at_start(client, file_id, revision, text);
    wait_for_editor_file(client, file_id, |file| file["conflicted"] == true);
}

/// A text of the writing pane in a conflict: the draft is "mine base", the disk "lost-token-42".
fn conflicted_note(rig: &Rig) -> (Client, String, PathBuf) {
    let repository = rig.path.join("writing-conflict");
    fs::create_dir_all(repository.join("Writing/Texts")).unwrap();
    let path = repository.join("Writing/Texts/note.md");
    fs::write(&path, "base\n").unwrap();
    let mut client = rig.client();
    let workspace = client.add_workspace(&repository, "conflict");
    let opened = client.call(
        "writing.document.open",
        json!({"workspaceId":workspace,"path":"Writing/Texts/note.md","kind":"text",
            "idempotencyKey":"open-note"}),
    );
    let file_id = opened["document"]["file"]["fileId"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = (file_id.as_str(), path.as_path());
    type_over_an_outside_write(&mut client, file, ("1", "mine "), "lost-token-42\n");
    (client, file_id, path)
}

fn version(author: &str, text: &str) -> (String, String) {
    (author.into(), text.into())
}

/// The kind of the error `client` gets for the choice `keep` on `file` as it was shown.
fn refused_choice(client: &mut Client, file: &Value, keep: &str) -> Value {
    client.request("file.save", choice(file, keep))["error"]["data"]["kind"].clone()
}

fn choice(file: &Value, keep: &str) -> Value {
    json!({"fileId":file["fileId"],"keep":keep,"baseRevision":file["revision"],
        "diskRevision":file["diskRevision"]})
}

#[test]
fn two_clients_choose_after_an_engine_restart_and_no_text_is_lost() {
    let mut rig = Rig::new();
    let (client, file_id, path) = conflicted_note(&rig);
    drop(client);
    rig.kill_engine();
    rig.start();
    let (mut client, mut other) = (rig.client(), rig.subscribed_client());
    let conflicted = |file: &Value| file["conflicted"] == true;
    let shown = wait_for_editor_file(&mut client, &file_id, conflicted);

    // A text that cannot be put in the history is not replaced.
    let database = rig.database_probe();
    database.refuse_file_versions(true).unwrap();
    for keep in ["draft", "disk"] {
        assert_eq!(refused_choice(&mut client, &shown, keep), "internal_error");
    }
    database.refuse_file_versions(false).unwrap();
    assert_eq!(
        wait_for_editor_file(&mut client, &file_id, conflicted),
        shown
    );
    assert_eq!(history(&mut client, &file_id), []);

    // The other client is told, and types on the revision it knew before the choice.
    client.call("file.save", choice(&shown, "draft"));
    let told = |event: &Value| event["fileId"] == file_id.as_str();
    other.wait_for_notification("file.changed_on_disk", told);
    // On the event it reads the file again: the same draft at the same revision, no conflict.
    let page = json!({"fileId":file_id,"fromLine":0,"lineCount":10});
    let read = other.call("file.read", page);
    assert_eq!(read["file"]["conflicted"], false);
    assert_eq!(read["file"]["revision"], shown["revision"]);
    assert_eq!(read["lines"][0]["text"], "mine base");
    type_at_start(&mut other, &file_id, "2", "z");
    wait_for_editor_file(&mut client, &file_id, |file| file["dirty"] == false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "zmine base\n");
    other.wait_for_notification("file.saved", |event| {
        event["file"]["fileId"] == file_id.as_str()
    });
    let conflicts = other.notifications("file.conflict");
    assert!(conflicts.is_empty(), "a second conflict: {conflicts:?}");

    let file = (file_id.as_str(), path.as_path());
    type_over_an_outside_write(&mut client, file, ("3", "more "), "lost-token-43\n");
    let shown = wait_for_editor_file(&mut client, &file_id, conflicted);
    other.call("file.save", choice(&shown, "disk"));
    assert_eq!(
        refused_choice(&mut client, &shown, "draft"),
        "stale_version"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "lost-token-43\n");
    let kept = history(&mut client, &file_id);
    assert_eq!(
        kept[..2],
        [
            version("you", "more zmine base"),
            version("external change", "lost-token-43")
        ]
    );
    assert!(kept.contains(&version("you", "zmine base")));
    assert!(kept.contains(&version("external change", "lost-token-42")));
}

#[test]
fn a_conflict_survives_an_engine_restart_and_ending_it_keeps_the_outside_text_in_history() {
    let mut rig = Rig::new();
    let (client, file_id, path) = conflicted_note(&rig);

    drop(client);
    rig.kill_engine();
    rig.start();
    let mut client = rig.client();
    wait_for_editor_file(&mut client, &file_id, |file| file["conflicted"] == true);
    let draft = first_line(&mut client, &file_id, json!({"source":"draft"}));
    let disk = first_line(&mut client, &file_id, json!({"source":"disk"}));
    assert_eq!(
        (draft.as_str(), disk.as_str()),
        ("mine base", "lost-token-42")
    );
    assert_eq!(history(&mut client, &file_id), []);

    // A command of the writing pane ends the conflict as a key does.
    client.call(
        "writing.format",
        json!({
            "fileId":file_id,"baseRevision":"2","kind":"bold",
            "range":{"start":{"line":0,"column":0},"end":{"line":0,"column":4}},
            "idempotencyKey":"bold-in-conflict"
        }),
    );
    let saved = |file: &Value| file["dirty"] == false;
    wait_for_editor_file(&mut client, &file_id, saved);
    assert_eq!(fs::read_to_string(&path).unwrap(), "**mine** base\n");

    let file = (file_id.as_str(), path.as_path());
    type_over_an_outside_write(&mut client, file, ("3", "more "), "lost-token-43\n");
    type_at_start(&mut client, &file_id, "4", "z");
    wait_for_editor_file(&mut client, &file_id, saved);
    assert_eq!(fs::read_to_string(&path).unwrap(), "zmore **mine** base\n");
    assert_eq!(
        history(&mut client, &file_id),
        [
            version("you", "zmore **mine** base"),
            version("external change", "lost-token-43"),
            version("you", "**mine** base"),
            version("external change", "lost-token-42"),
        ]
    );
}
