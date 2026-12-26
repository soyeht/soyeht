//! Prompt attachments end to end: staging through the engine, the ACP block
//! each agent receives for its advertised capabilities, limits, persistence
//! and the transcript after a restart and a native replay.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_protocol::{AttachmentRef, attachment::attachment_frames, limits};
use soyeht_store::database::Store;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[path = "support/disk_gate.rs"]
mod disk_gate;
mod support;
use disk_gate::Gate;
use support::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage-bytes";
const THUMBNAIL: &[u8] = b"\x89PNG\r\n\x1a\nthumb";

/// Sends `bytes` as type-3 frames ahead of the request that names `id`.
fn upload(client: &mut Client, id: &str, bytes: &[u8]) {
    let reference = AttachmentRef {
        attachment_id: id.into(),
        mime_type: "application/octet-stream".into(),
        name: "upload".into(),
        bytes: bytes.len().to_string(),
    };
    for frame in attachment_frames(&reference, bytes).unwrap() {
        frame.write_to(&mut client.socket).unwrap();
    }
}

fn uploaded_image(id: &str) -> Value {
    json!({"kind":"image","name":"screen shot.png","mimeType":"image/png",
        "bytes":PNG.len().to_string(),"attachmentId":id,"thumbnail":STANDARD.encode(THUMBNAIL)})
}

fn inline_notes() -> Value {
    json!({"kind":"text","name":"notes.md","mimeType":"text/markdown","bytes":"9",
        "data":STANDARD.encode("# Notes\n\n")})
}

fn host_file(path: &Path) -> Value {
    json!({"kind":"file","name":"report.pdf","mimeType":"application/pdf","bytes":"1",
        "path":path})
}

/// A file of this computer, for a message to name.
fn report(rig: &Rig) -> PathBuf {
    let report = rig.path.join("report.pdf");
    fs::write(&report, b"report").unwrap();
    report
}

/// The blocks after the text that the fake agent reported for one turn.
fn reported_blocks(rig: &Rig, session: &str) -> Vec<Value> {
    let deadline = Instant::now() + ASYNC_ASSERTION_TIMEOUT;
    loop {
        let reported = rig.native_session(session)["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|turn| {
                turn[0]
                    .as_str()?
                    .strip_prefix("block-report:")
                    .map(str::to_owned)
            })
            .next_back();
        if let Some(report) = reported {
            return serde_json::from_str::<Vec<Value>>(&report).unwrap();
        }
        assert!(Instant::now() < deadline, "the agent never reported blocks");
        thread::sleep(Duration::from_millis(20));
    }
}

fn session_id(client: &mut Client, pane: &str) -> String {
    client.pane(pane)["agent"]["sessionId"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn staged_path(attachment: &Value) -> String {
    attachment["path"].as_str().unwrap().to_owned()
}

#[test]
fn each_attachment_reaches_the_agent_in_the_richest_form_it_advertised() {
    let rig = Rig::new();
    let report = rig.path.join("report.pdf");
    fs::write(&report, b"%").unwrap();
    let (mut client, pane) = rig.agent();
    let session = session_id(&mut client, &pane);
    let id = "10213243-5465-4768-99aa-bbccddeeff00";
    upload(&mut client, id, PNG);
    let params = json!({"paneId":pane,"text":"report-blocks","idempotencyKey":"rich",
        "attachments":[uploaded_image(id),inline_notes(),host_file(&report)]});
    let first = client.call("pane.prompt", params.clone());

    let blocks = reported_blocks(&rig, &session);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(
        blocks[0],
        json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(PNG)})
    );
    assert_eq!(blocks[1]["type"], "resource");
    assert_eq!(blocks[1]["resource"]["text"], "# Notes\n\n");
    assert_eq!(blocks[1]["resource"]["mimeType"], "text/markdown");
    assert_eq!(blocks[2]["type"], "resource_link");
    assert_eq!(blocks[2]["name"], "report.pdf");
    let canonical = soyeht_platform::fs::canonicalize(&report).unwrap();
    // A Windows drive path is `file:///C:/...`: the drive follows the slash.
    let text = canonical.to_str().unwrap().replace('\\', "/");
    assert_eq!(
        blocks[2]["uri"],
        format!("file://{}{text}", if cfg!(windows) { "/" } else { "" })
    );

    let transcript = wait_for_user_message(&mut client, &pane, "report-blocks");
    let user = transcript
        .iter()
        .find(|message| message["role"] == "user")
        .unwrap();
    let attachments = user["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 3);
    assert_eq!(attachments[0]["name"], "screen shot.png");
    assert_eq!(attachments[0]["thumbnail"], STANDARD.encode(THUMBNAIL));
    assert!(
        attachments
            .iter()
            .all(|item| item.get("data").is_none() && item.get("attachmentId").is_none())
    );
    let image = staged_path(&attachments[0]);
    let image = image.replace('\\', "/");
    assert!(image.contains("/prompt-attachments/") && image.ends_with("/screen shot.png"));
    assert_eq!(fs::read(&image).unwrap(), PNG);
    assert_eq!(
        fs::read(staged_path(&attachments[1])).unwrap(),
        b"# Notes\n\n"
    );
    assert_eq!(staged_path(&attachments[2]), canonical.to_str().unwrap());

    // The same bytes repeat the prompt; different bytes under the key conflict.
    let mut retry = rig.client();
    upload(&mut retry, id, PNG);
    assert_eq!(retry.call("pane.prompt", params.clone()), first);
    let mut changed = rig.client();
    upload(&mut changed, id, b"\x89PNG\r\n\x1a\nimage-bytez");
    assert_eq!(
        changed.request("pane.prompt", params)["error"]["data"]["kind"],
        "idempotency_conflict"
    );
}

#[test]
fn an_agent_without_prompt_capabilities_receives_links_to_staged_files() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent_with(&["--prompt-capabilities", "none"]);
    let session = session_id(&mut client, &pane);
    let id = "20314253-6475-4869-aabb-ccddeeff0011";
    upload(&mut client, id, PNG);
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"report-blocks","idempotencyKey":"links",
            "attachments":[uploaded_image(id),inline_notes()]}),
    );
    let blocks = reported_blocks(&rig, &session);
    assert!(
        blocks.iter().all(|block| block["type"] == "resource_link"),
        "{blocks:?}"
    );
    assert_eq!(blocks[0]["name"], "screen shot.png");
    assert_eq!(blocks[0]["mimeType"], "image/png");
    assert_eq!(blocks[0]["size"], PNG.len());
    let uri = blocks[0]["uri"].as_str().unwrap();
    assert!(uri.starts_with("file://") && uri.ends_with("/screen%20shot.png"));
    let staged =
        soyeht_store::agents::transcript(&Store::open(&rig.path).unwrap(), &pane, None, 50)
            .unwrap()
            .items
            .into_iter()
            .find_map(|message| message.attachments)
            .unwrap();
    assert_eq!(fs::read(staged[0].path.as_ref().unwrap()).unwrap(), PNG);
}

#[test]
fn limits_are_refused_with_a_clear_error_and_the_connection_stays_usable() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let refused = |client: &mut Client, attachments: Value, kind: &str| {
        let response = client.request(
            "pane.prompt",
            json!({"paneId":pane,"text":"hello","attachments":attachments,
                "idempotencyKey":uuid::Uuid::new_v4().to_string()}),
        );
        assert_eq!(response["error"]["data"]["kind"], kind, "{response}");
        response["error"]["message"].as_str().unwrap().to_owned()
    };

    let many = vec![inline_notes(); limits::PROMPT_ATTACHMENTS + 1];
    let message = refused(&mut client, json!(many), "attachment_limit_exceeded");
    assert!(message.contains("at most 20"), "{message}");

    let large = "00112233-4455-4677-8899-aabbccddeeff";
    let bytes = vec![1u8; limits::PROMPT_ATTACHMENT_BYTES + 1];
    upload(&mut client, large, &bytes);
    let file = json!({"kind":"file","name":"big.bin","mimeType":"application/octet-stream",
        "bytes":bytes.len().to_string(),"attachmentId":large});
    let message = refused(&mut client, json!([file]), "attachment_limit_exceeded");
    assert!(
        message.contains("big.bin") && message.contains("10 MiB"),
        "{message}"
    );

    // Over the total, the frames are discarded and the request reports it.
    let first = "11112233-4455-4677-8899-aabbccddeeff";
    let second = "22112233-4455-4677-8899-aabbccddeeff";
    let half = vec![2u8; limits::PROMPT_ATTACHMENT_TOTAL_BYTES / 2 + 1];
    upload(&mut client, first, &half);
    upload(&mut client, second, &half);
    let pair = |id: &str| {
        json!({"kind":"file","name":"half.bin","mimeType":"application/octet-stream",
            "bytes":half.len().to_string(),"attachmentId":id})
    };
    let message = refused(
        &mut client,
        json!([pair(first), pair(second)]),
        "attachment_limit_exceeded",
    );
    assert!(message.contains("20 MiB"), "{message}");

    let inline = json!({"kind":"file","name":"inline.bin","mimeType":"application/octet-stream",
        "bytes":(limits::PROMPT_ATTACHMENT_INLINE_BYTES + 1).to_string(),
        "data":STANDARD.encode(vec![0u8; limits::PROMPT_ATTACHMENT_INLINE_BYTES + 1])});
    // The schema bounds inline data to the same limit.
    refused(&mut client, json!([inline]), "invalid_params");

    let mut wrong_size = inline_notes();
    wrong_size["bytes"] = json!("3");
    refused(&mut client, json!([wrong_size]), "invalid_params");
    let missing = rig.path.join("missing.pdf");
    refused(&mut client, json!([host_file(&missing)]), "invalid_params");
    let mut two_sources = inline_notes();
    two_sources["path"] = json!("/etc/hosts");
    refused(&mut client, json!([two_sources]), "invalid_params");
    let mut mislabeled = inline_notes();
    mislabeled["kind"] = json!("image");
    refused(&mut client, json!([mislabeled]), "invalid_params");

    let accepted = client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","attachments":[inline_notes()],
            "idempotencyKey":"after-refusals"}),
    );
    assert!(accepted["promptId"].is_string());
    assert!(
        !rig.path.join("prompt-attachments").exists()
            || fs::read_dir(rig.path.join("prompt-attachments"))
                .unwrap()
                .count()
                == 1,
        "refused prompts stage nothing"
    );
}

#[test]
fn a_queued_attachment_survives_restart_and_native_replay_keeps_it_in_the_transcript() {
    let mut rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let session = session_id(&mut client, &pane);
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"slow","idempotencyKey":"hold"}),
    );
    client.wait_state(&pane, "working");
    let id = "30415263-7485-496a-bbcc-ddeeff001122";
    upload(&mut client, id, PNG);
    let queued = client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"report-blocks","idempotencyKey":"queued-image",
            "attachments":[uploaded_image(id)]}),
    );
    rig.kill_engine();
    let queue = soyeht_store::agents::queue(&Store::open(&rig.path).unwrap(), &pane).unwrap();
    let item = queue
        .iter()
        .find(|item| Some(item.prompt_id.as_str()) == queued["promptId"].as_str())
        .unwrap();
    let path = item.attachments.as_ref().unwrap()[0].path.clone().unwrap();
    assert_eq!(fs::read(&path).unwrap(), PNG);

    rig.start();
    let mut restored = rig.client();
    let blocks = reported_blocks(&rig, &session);
    assert_eq!(blocks[0]["data"], STANDARD.encode(PNG));
    let live = wait_for_user_message(&mut restored, &pane, "report-blocks");
    drop(restored);

    let replayed = restart_and_wait_for_replay(&mut rig, &pane, &live);
    let attachments: Vec<_> = replayed
        .iter()
        .filter(|message| message["role"] == "user")
        .filter_map(|message| message["attachments"].as_array())
        .flatten()
        .collect();
    assert_eq!(attachments.len(), 1, "{replayed:?}");
    assert_eq!(attachments[0]["kind"], "image");
    assert_eq!(attachments[0]["mimeType"], "image/png");
    assert_eq!(attachments[0]["bytes"], PNG.len().to_string());
}

fn inline_file(name: &str, bytes: &[u8]) -> Value {
    json!({"kind":"text","name":name,"mimeType":"text/markdown","bytes":bytes.len().to_string(),
        "data":STANDARD.encode(bytes)})
}

/// Every file under the staging folder, by its name.
fn staged_files(rig: &Rig) -> Vec<String> {
    let folders = fs::read_dir(rig.path.join("prompt-attachments"));
    let mut names: Vec<_> = folders
        .into_iter()
        .flatten()
        .flat_map(|folder| fs::read_dir(folder.unwrap().path()).unwrap())
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// One file that cannot be written refuses the message, and what was written of it goes. What an
/// earlier message was sent with stays, though the refused one carries it too.
#[test]
fn a_message_with_a_file_that_cannot_be_written_is_refused_whole() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let ask = |client: &mut Client, text: &str, files: Value| {
        let params = json!({"paneId":pane,"text":text,"attachments":files,"idempotencyKey":text});
        client.request("pane.prompt", params)
    };
    let kept = inline_file("kept.md", b"kept");
    ask(&mut client, "first", json!([kept]));
    client.wait_state(&pane, "idle");
    // Something else is where the last file goes.
    let taken = rig
        .path
        .join("prompt-attachments")
        .join(sha256(b"blocked"))
        .join("blocked.md");
    fs::create_dir_all(&taken).unwrap();

    let new = inline_file("new.md", b"new");
    let blocked = inline_file("blocked.md", b"blocked");
    let refused = ask(&mut client, "second", json!([kept, new, blocked]));

    assert!(refused["error"].is_object(), "{refused}");
    wait_until("only the first message's file stays", || {
        staged_files(&rig) == ["blocked.md", "kept.md"]
    });
    assert!(
        !rig.path
            .join("prompt-attachments")
            .join(sha256(b"new"))
            .exists()
    );
    let accepted = ask(&mut client, "third", json!([kept, new]));
    assert_eq!(accepted["result"]["queued"], true, "{accepted}");
    let said = wait_for_user_message(&mut client, &pane, "third");
    assert!(said.iter().all(|message| message["text"] != "second"));
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The pane closes while the files are on their way: nobody will read them.
#[test]
fn the_files_of_a_message_go_when_its_pane_closes_before_it_is_queued() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let gate = Gate::close(&rig, "pane.prompt");
    let prompt = client.send(
        "pane.prompt",
        json!({"paneId":pane,"text":"late","idempotencyKey":"late",
            "attachments":[inline_file("late.md", b"late")]}),
    );
    gate.wait_for(1);
    rig.client().call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"close"}),
    );
    drop(gate);

    let refused = client.wait(prompt);
    assert_eq!(refused["error"]["data"]["kind"], "not_found", "{refused}");
    wait_until("the refused message's file goes", || {
        fs::read_dir(rig.path.join("prompt-attachments"))
            .unwrap()
            .count()
            == 0
    });
}

/// The agent gets the message only once its file is on the disk, whether or not the client that sent
/// it is still there.
#[test]
fn a_message_whose_client_went_away_is_sent_once_its_file_is_written() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    client.call("events.subscribe", json!({"since":"0"}));
    let mut other = rig.client();
    let gate = Gate::close(&rig, "pane.prompt");
    client.send(
        "pane.prompt",
        json!({"paneId":pane,"text":"from the phone","idempotencyKey":"phone",
            "attachments":[inline_file("phone.md", b"phone")]}),
    );
    gate.wait_for(1);
    assert!(transcript_items(&mut other, &pane).is_empty());
    let queue = other.call("pane.queue.list", json!({"paneId":pane}));
    assert_eq!(queue["items"], json!([]));
    assert_eq!(staged_files(&rig), Vec::<String>::new());
    let closed = || {
        let log = fs::read_to_string(rig.path.join("engine.log")).unwrap();
        log.matches("engine.connection_closed").count()
    };
    let before = closed();
    drop(client);
    // It learns that when it has something to tell the phone: here, that the person writes a draft.
    let mut told = 0;
    wait_until("the engine sees that the phone is gone", || {
        told += 1;
        let draft = json!({"paneId":pane,"active":told % 2 == 1,
            "idempotencyKey":format!("draft-{told}")});
        other.call("pane.draft", draft);
        closed() > before
    });
    drop(gate);

    wait_for_user_message(&mut other, &pane, "from the phone");
    assert_eq!(staged_files(&rig), ["phone.md"]);
}

/// The disk answers only after the client has given up: the message is not sent behind its back, and
/// until the work returns the connection sends no other message with files. `file` is the file of the
/// message with this text.
fn assert_refused_until_the_disk_answers(rig: &Rig, file: impl Fn(&str) -> Value) {
    let (mut client, pane) = rig.agent();
    let ask = |client: &mut Client, text: &str| {
        let params = json!({"paneId":pane,"text":text,"attachments":[file(text)],
            "idempotencyKey":text});
        client.request("pane.prompt", params)
    };
    // Only the late message is given no time.
    let no_time = rig.path.join("test-prompt-files-wait-ms");
    fs::write(&no_time, "50").unwrap();
    let gate = Gate::close(rig, "pane.prompt");
    let late = ask(&mut client, "late");
    fs::remove_file(no_time).unwrap();
    let said = late["error"]["message"].as_str().unwrap_or_default();
    assert!(said.contains("it was not sent"), "{late}");
    let behind = ask(&mut client, "behind");
    assert_eq!(behind["error"]["data"]["kind"], "pane_busy", "{behind}");
    // The late message was refused so soon that its work may not be at the gate yet.
    gate.wait_for(1);
    drop(gate);

    wait_until("the connection sends files again", || {
        ask(&mut client, "after")["result"]["queued"] == true
    });
    let said = wait_for_user_message(&mut client, &pane, "after");
    let of_the_person = said.iter().filter(|message| message["role"] == "user");
    assert_eq!(of_the_person.count(), 1, "{said:?}");
}

#[test]
fn a_message_whose_files_take_too_long_is_refused_and_so_is_the_next_until_they_are_written() {
    let rig = Rig::new();
    assert_refused_until_the_disk_answers(&rig, |text| {
        inline_file(&format!("{text}.md"), text.as_bytes())
    });
    wait_until("the refused message's file goes", || {
        staged_files(&rig) == ["after.md"]
    });
}

/// A file of this computer is only looked up, and a disk that does not answer holds that too.
#[test]
fn a_message_whose_file_is_not_found_in_time_is_refused_and_so_is_the_next_until_it_is() {
    let rig = Rig::new();
    let report = report(&rig);
    assert_refused_until_the_disk_answers(&rig, |_| host_file(&report));
}

/// The named file is looked up before a byte that came with it is written.
#[test]
fn a_message_with_sent_bytes_and_a_named_file_that_is_missing_stages_nothing() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let files = json!([
        inline_file("sent.md", b"sent"),
        host_file(&rig.path.join("gone.pdf"))
    ]);
    let params = json!({"paneId":pane,"text":"both","attachments":files,"idempotencyKey":"both"});
    let refused = client.request("pane.prompt", params);
    let said = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        said.contains("is not a readable file on this computer") && !said.contains("this Mac"),
        "{refused}"
    );
    assert!(!rig.path.join("prompt-attachments").exists());
}

/// A repeat of a message is the same message, though the file it names is gone by then.
#[test]
fn a_message_that_names_a_file_is_sent_once_when_it_is_repeated() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let report = report(&rig);
    let params = json!({"paneId":pane,"text":"look","attachments":[host_file(&report)],
        "idempotencyKey":"once"});
    let sent = client.call("pane.prompt", params.clone());
    fs::remove_file(&report).unwrap();
    assert_eq!(client.call("pane.prompt", params), sent);
}

/// What a repeat is compared by is the path that was sent, which is known without the disk.
#[test]
fn a_repeat_that_names_the_same_file_by_another_path_is_another_message() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let report = report(&rig);
    let ask = |client: &mut Client, path: &Path| {
        let params = json!({"paneId":pane,"text":"look","attachments":[host_file(path)],
            "idempotencyKey":"once"});
        client.request("pane.prompt", params)
    };
    assert_eq!(ask(&mut client, &report)["result"]["queued"], true);
    let refused = ask(&mut client, &rig.path.join(".").join("report.pdf"));
    let kind = &refused["error"]["data"]["kind"];
    assert_eq!(kind, "idempotency_conflict", "{refused}");
}
