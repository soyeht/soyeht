//! The rendered view of a terminal pane, through the running engine (contract 28): the record
//! the harness writes under the session id Soyeht chose is found by that id, read, and followed.

use super::*;

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

/// The folder the engine looks for records in, in place of the person's home, and the record of
/// `SESSION` in it (its folder made).
fn record_in_home(rig: &Rig) -> (PathBuf, PathBuf) {
    let home = rig.path.join("record-home");
    fs::write(
        rig.path.join("test-record-home"),
        home.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let record = home.join(format!(".claude/projects/-work/{SESSION}.jsonl"));
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    (home, record)
}

fn line(id: &str, role: &str, text: &str) -> String {
    format!(
        "{{\"type\":\"{role}\",\"uuid\":\"{id}\",\"message\":{{\"role\":\"{role}\",\"content\":\"{text}\"}}}}\n"
    )
}

#[cfg(unix)]
#[test]
fn a_terminal_harness_is_read_from_the_record_its_session_id_names() {
    let mut rig = Rig::new();
    let terminal = rig.path.join("managed-terminal");
    write_script(
        &terminal,
        "#!/bin/sh\nwhile IFS= read -r line; do :; done\n",
    );
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "View", &rig.path, "view-workspace");
    let pane = client.call(
        "pane.create",
        json!({"workspaceId":workspace,"mode":"terminal","idempotencyKey":"view-pane"}),
    )["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    // A plain terminal has no record Soyeht could name.
    let plain = client.call("pane.view.read", json!({"paneId":pane}));
    assert_eq!(plain["state"], "unbound");

    drop(client);
    rig.kill_engine();
    rig.install_terminal_harness_session(&pane, &terminal, &"c".repeat(64));
    rig.set_record_session(&pane, SESSION);
    let (home, record) = record_in_home(&rig);
    // Another session's record, newer than ours, is not ours.
    fs::write(
        home.join(".claude/projects/-work/other.jsonl"),
        line("z", "user", "someone else"),
    )
    .unwrap();
    fs::write(
        &record,
        line("u1", "user", "hello") + &line("a1", "assistant", ""),
    )
    .unwrap();
    rig.start();

    let mut client = rig.client();
    wait_until("the record was not read", || {
        let page = client.call("pane.view.read", json!({"paneId":pane}));
        page["state"] == "live"
            && page["items"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
    });
    let page = client.call("pane.view.read", json!({"paneId":pane}));
    assert_eq!(page["harness"], "registry.claude-acp");
    assert_eq!(page["items"][0]["kind"], "user_message");
    assert_eq!(page["items"][0]["text"], "hello");
    let seen = page["lastSeq"].as_str().unwrap().to_owned();
    let epoch = page["epoch"].as_str().unwrap().to_owned();

    let mut file = fs::OpenOptions::new().append(true).open(&record).unwrap();
    file.write_all(line("u2", "user", "again").as_bytes())
        .unwrap();
    wait_until("the new line was not followed", || {
        let page = client.call(
            "pane.view.read",
            json!({"paneId":pane,"afterSeq":seen,"epoch":epoch}),
        );
        page["items"][0]["text"] == "again"
    });
}

#[cfg(unix)]
#[test]
fn a_harness_the_person_started_tells_its_session_through_the_command_in_its_pane() {
    use super::terminal_sender::{create_terminal, pane_binding, stderr};
    let rig = Rig::new();
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Bind", &rig.path, "bind-workspace");
    let pane = create_terminal(&mut client, &workspace, "bind-pane");
    let binding = pane_binding(&rig, &mut client, &pane, "binding.txt");
    // A shell the person started a harness in: Soyeht chose no session for it.
    assert_eq!(
        client.call("pane.view.read", json!({"paneId":pane}))["state"],
        "unbound"
    );

    let (_, record) = record_in_home(&rig);
    fs::write(&record, line("u1", "user", "hello")).unwrap();

    // The hook's payload, as the harness gives it: the session and the path of its record.
    let payload = json!({
        "hook_event_name": "SessionStart",
        "session_id": SESSION,
        "transcript_path": fs::canonicalize(&record).unwrap(),
    });
    // The hook command takes the payload on standard input, as the hook Soyeht installs does.
    let said = hook(&rig, Some(&binding), &payload);
    assert!(said.status.success(), "{}", stderr(&said));
    assert_eq!(stdout_json(&said), json!({}));

    wait_until("the record of the session it told was not read", || {
        let page = client.call("pane.view.read", json!({"paneId":pane}));
        page["state"] == "live" && page["items"][0]["text"] == "hello"
    });
    // Where there is no usable binding the command ends quietly, so the harness shows no hook
    // error: outside a pane, and with a binding of a process that is not the pane's any more.
    for binding in [None, Some("not-a-binding")] {
        let quiet = hook(&rig, binding, &payload);
        assert!(quiet.status.success(), "{}", stderr(&quiet));
        assert_eq!(stdout_json(&quiet), json!({}));
        // What it says of it is one log line, not an error report.
        let said = stderr(&quiet);
        assert!(said.contains("cli.session_hook_ended"), "{said}");
        assert!(!said.contains("\"error\""), "{said}");
    }
}

/// Runs `soyeht __session-hook` with `payload` on its standard input.
#[cfg(unix)]
fn hook(rig: &Rig, binding: Option<&str>, payload: &Value) -> std::process::Output {
    use super::terminal_sender::soyeht_command;
    let mut child = soyeht_command(rig, binding, &["__session-hook", "registry.claude-acp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[cfg(unix)]
fn stdout_json(output: &std::process::Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}
