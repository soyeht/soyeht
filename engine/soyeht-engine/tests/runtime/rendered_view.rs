//! The rendered view of a terminal pane, through the running engine (contract 28): the record
//! the harness writes under the session id Soyeht chose is found by that id, read, and followed.

use super::*;

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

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
    let home = rig.path.join("record-home");
    fs::write(
        rig.path.join("test-record-home"),
        home.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let record = home.join(format!(".claude/projects/-work/{SESSION}.jsonl"));
    fs::create_dir_all(record.parent().unwrap()).unwrap();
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
