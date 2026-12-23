use super::*;

/// The lines of one text of the file: its draft, its disk text or a version of its history.
fn lines(client: &mut Client, file_id: &str, source: Value) -> Vec<String> {
    let mut params = json!({"fileId":file_id,"fromLine":0,"lineCount":10});
    params
        .as_object_mut()
        .unwrap()
        .extend(source.as_object().unwrap().clone());
    client.call("file.read", params)["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect()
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
            let text = lines(client, file_id, source);
            let author = version["author"]["name"].as_str().unwrap().to_owned();
            (author, text[0].clone())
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

#[test]
fn a_conflict_survives_an_engine_restart_and_ending_it_keeps_the_outside_text_in_history() {
    let mut rig = Rig::new();
    let repository = rig.path.join("writing-conflict");
    fs::create_dir_all(repository.join("Writing/Texts")).unwrap();
    let path = repository.join("Writing/Texts/note.md");
    fs::write(&path, "base\n").unwrap();
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Conflict", &repository, "conflict-workspace");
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

    drop(client);
    rig.kill_engine();
    rig.start();
    let mut client = rig.client();
    wait_for_editor_file(&mut client, &file_id, |file| file["conflicted"] == true);
    let draft = lines(&mut client, &file_id, json!({"source":"draft"}));
    let disk = lines(&mut client, &file_id, json!({"source":"disk"}));
    assert_eq!(
        (draft[0].as_str(), disk[0].as_str()),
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

    type_over_an_outside_write(&mut client, file, ("3", "more "), "lost-token-43\n");
    type_at_start(&mut client, &file_id, "4", "z");
    wait_for_editor_file(&mut client, &file_id, saved);
    assert_eq!(fs::read_to_string(&path).unwrap(), "zmore **mine** base\n");
    let version = |author: &str, text: &str| (author.to_owned(), text.to_owned());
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
