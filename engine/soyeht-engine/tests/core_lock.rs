//! Terminal output keeps flowing while a slow external source blocks (ADR 0079).
//! The fixture is a POSIX shell script that sleeps, so the check runs where there is a
//! shell; the lock rule itself is the same on every system.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/disk_gate.rs"]
mod disk_gate;
mod support;

use disk_gate::{Gate, reply_after_the_others};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use support::{Client, Rig, Ticker, longest_gap, wait_until};

/// How long the fake usage source blocks. Before ADR 0079 the engine held its
/// Core lock for all of it, and no terminal output reached any client.
const SLOW_SOURCE: Duration = Duration::from_secs(5);
/// A window with no slow work, measured first on the same rig and load.
const CONTROL_WINDOW: Duration = Duration::from_secs(2);
/// A gap under the slow source is allowed this many times the control gap,
/// for scheduling noise on a loaded machine.
const CONTROL_FACTOR: u32 = 4;
/// The floor of the allowed gap, so a very quiet control does not make the
/// bound flaky.
const GAP_FLOOR: Duration = Duration::from_millis(750);
/// The ceiling of the allowed gap: half the blocking source, so the old
/// behaviour (one gap as long as the source) can never pass.
const GAP_CEILING: Duration = Duration::from_millis(2_500);

fn install_slow_usage_source(rig: &Rig) {
    let directory = rig.usage_readers();
    fs::create_dir_all(&directory).unwrap();
    let source = directory.join("second-source");
    fs::write(
        &source,
        format!("#!/bin/sh\nexec sleep {}\n", SLOW_SOURCE.as_secs()),
    )
    .unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The agent asks for a file as `prompt` says, its `method` is held at the disk, and the others are
/// served meanwhile. What the agent was told.
fn answer_after_the_others(note: &str, method: &str, prompt: &str) -> String {
    let rig = Rig::new();
    let path = rig.path.join("agent-note.txt");
    fs::write(&path, note).unwrap();
    let (mut client, pane) = rig.agent();
    let text = format!("{prompt}:{}", path.display());
    disk_gate::others_served_during(&rig, method, || {
        let prompt = json!({"paneId":pane,"text":text,"idempotencyKey":"file"});
        client.call("pane.prompt", prompt)
    });
    client.wait_state(&pane, "idle");
    let mut told = None;
    wait_until("the agent says what it was told", || {
        // The turn also leaves a thought and its usage as items of the assistant.
        let items = support::transcript_items(&mut client, &pane);
        let mut said = items.iter().filter(|item| item["kind"] == "message");
        told = said.rfind(|item| item["role"] == "assistant").cloned();
        told.is_some()
    });
    let told = told.unwrap()["text"].as_str().unwrap().to_owned();
    format!("{told}\n{}", fs::read_to_string(&path).unwrap())
}

/// A write is flushed twice before it is done, which takes as long as the disk needs.
#[test]
fn the_write_of_an_agent_holds_back_nobody_else() {
    let told = answer_after_the_others("before\n", "fs/write_text_file", "fs-write");
    assert_eq!(told, "fs/write_text_file: {}\nattacker\n");
}

#[test]
fn the_read_of_an_agent_holds_back_nobody_else() {
    let told = answer_after_the_others("before\n", "fs/read_text_file", "fs-read");
    let read = "fs/read_text_file: {\"content\":\"before\\n\"}\nbefore\n";
    assert_eq!(told, read);
}

#[test]
fn terminal_output_keeps_flowing_while_a_usage_source_blocks() {
    let rig = Rig::new();
    install_slow_usage_source(&rig);
    let mut client = rig.client();
    let (_, pane) = client.create(&rig);
    let ticker = Ticker::start(&rig, &mut client, &pane);
    let control_start = Instant::now();
    thread::sleep(CONTROL_WINDOW);
    let control_end = Instant::now();

    let slow_start = Instant::now();
    let refresh = thread::spawn({
        let mut caller = rig.client();
        move || {
            caller.request(
                "usage.refresh",
                json!({"provider":"codex","idempotencyKey":"slow-usage"}),
            )
        }
    });
    // Another connection's request is answered while the source blocks.
    thread::sleep(Duration::from_millis(500));
    let status_started = Instant::now();
    let status = client.call("engine.status", json!({}));
    let status_latency = status_started.elapsed();
    let reply: Value = refresh.join().unwrap();
    let slow_end = Instant::now();
    let arrivals = ticker.finish();

    let refresh_duration = slow_end - slow_start;
    let control_gap = longest_gap(&arrivals, control_start, control_end);
    let slow_gap = longest_gap(&arrivals, slow_start, slow_end);
    let allowed = (control_gap * CONTROL_FACTOR).clamp(GAP_FLOOR, GAP_CEILING);
    eprintln!(
        "core lock: refresh={refresh_duration:?} control_gap={control_gap:?} slow_gap={slow_gap:?} allowed={allowed:?} status_latency={status_latency:?} frames={}",
        arrivals.len()
    );
    assert!(reply.get("error").is_none(), "{reply}");
    assert_eq!(reply["result"]["providers"][0]["state"], "unavailable");
    assert!(
        refresh_duration >= SLOW_SOURCE - Duration::from_millis(500),
        "the fake usage source did not block: {refresh_duration:?}"
    );
    assert!(status["generation"].is_number());
    assert!(
        status_latency < GAP_CEILING,
        "another connection waited behind the usage source: {status_latency:?}"
    );
    assert!(
        slow_gap <= allowed,
        "terminal output stalled for {slow_gap:?} behind the usage source (control {control_gap:?})"
    );
}

/// How long the supervisor stays stopped: longer than its client waits for an answer
/// (`soyeht_ptyd::client::IO_TIMEOUT`, five seconds), so the calls in flight time out and the
/// connection is dropped while the supervisor still holds their requests. The engine's tick asks
/// it for output every few milliseconds, so before ADR 0117 the Core lock was held for that
/// whole wait, and several waits in a row.
const STOPPED_FOR: Duration = Duration::from_millis(6_500);

/// Stops the supervisor process, and continues it when dropped, so a failed assertion does not
/// leave a stopped process behind.
struct Stopped(u32);

impl Stopped {
    fn signal(pid: u32, signal: &str) {
        let status = Command::new("kill")
            .arg(signal)
            .arg(pid.to_string())
            .status()
            .unwrap();
        assert!(status.success(), "kill {signal} {pid} failed");
    }

    fn new(pid: u32) -> Self {
        Self::signal(pid, "-STOP");
        Self(pid)
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        Self::signal(self.0, "-CONT");
    }
}

/// Stops the supervisor for [`STOPPED_FOR`] and returns the longest wait of a status request on
/// another connection in that time. The tick's reads are waiting for the supervisor meanwhile,
/// and so is whatever `meanwhile` starts once the supervisor is stopped.
fn worst_status_latency_while_the_supervisor_is_stopped(
    rig: &Rig,
    other: &mut support::Client,
    meanwhile: impl FnOnce(),
) -> Duration {
    assert!(other.call("engine.status", json!({}))["generation"].is_number());
    let stopped = Stopped::new(rig.ptyd.id());
    meanwhile();
    thread::sleep(Duration::from_millis(300));
    let window = Instant::now() + STOPPED_FOR;
    let mut worst = Duration::ZERO;
    while Instant::now() < window {
        let started = Instant::now();
        let status = other.call("engine.status", json!({}));
        worst = worst.max(started.elapsed());
        assert!(status["generation"].is_number());
        thread::sleep(Duration::from_millis(50));
    }
    drop(stopped);
    eprintln!("core lock: worst status latency with the supervisor stopped = {worst:?}");
    worst
}

fn prompt_with_a_file(pane: &str) -> Value {
    json!({"paneId":pane,"text":"report-blocks","idempotencyKey":"with-a-file","attachments":[
        {"kind":"text","name":"notes.md","mimeType":"text/markdown","bytes":"9",
            "data":"IyBOb3RlcwoK"}]})
}

/// A message carries up to 20 MiB of files, each flushed before the message is queued.
#[test]
fn writing_the_files_of_a_message_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let params = prompt_with_a_file(&pane);
    let reply = disk_gate::reply_after_the_others(&rig, &mut client, "pane.prompt", params);
    assert_eq!(reply["result"]["queued"], true, "{reply}");
}

/// A file already on this computer is only looked up, but its disk can be as slow as any other.
#[test]
fn finding_a_file_a_message_names_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let file = rig.path.join("report.pdf");
    fs::write(&file, b"report").unwrap();
    let params = json!({"paneId":pane,"text":"look at this","idempotencyKey":"named","attachments":[
        {"kind":"file","name":"report.pdf","mimeType":"application/pdf","bytes":"6","path":file}]});
    let reply = disk_gate::reply_after_the_others(&rig, &mut client, "pane.prompt", params);
    assert_eq!(reply["result"]["queued"], true, "{reply}");
}

/// The agent gets the bytes of a small file, which are read again when its message is next.
#[test]
fn reading_the_files_of_the_next_message_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let queued = disk_gate::others_served_during(&rig, "session/prompt", || {
        client.call("pane.prompt", prompt_with_a_file(&pane))
    });
    assert_eq!(queued["queued"], true);
    client.wait_state(&pane, "idle");
    wait_until("the message reached the agent", || {
        support::transcript_items(&mut client, &pane)
            .iter()
            .any(|item| item["role"] == "user" && item["text"] == "report-blocks")
    });
}

#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_that_do_not_need_it() {
    let rig = Rig::new();
    let mut client = rig.client();
    let (_, pane) = client.create(&rig);
    let mut other = rig.client();

    let worst = worst_status_latency_while_the_supervisor_is_stopped(&rig, &mut other, || {});

    assert!(
        worst < GAP_FLOOR,
        "a request waited {worst:?} behind the stopped supervisor"
    );
    // The engine connects again once the supervisor answers, and the terminal works: the
    // requests that timed out are not answered to the ones after them.
    let mut attempt = 0;
    wait_until("the terminal accepts input again", || {
        attempt += 1;
        let reply = client.request(
            "pane.input",
            json!({"paneId":pane,"bytes":"ZWNobyBva1xuCg==","idempotencyKey":format!("after-stop-{attempt}")}),
        );
        reply.get("error").is_none()
    });
}

/// An agent polls the supervisor for its output, its terminals and its language servers on every
/// tick (ADR 0119); that wait is off the lock too.
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_an_agent_polls_it() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let mut other = rig.client();

    let worst = worst_status_latency_while_the_supervisor_is_stopped(&rig, &mut other, || {});

    assert!(
        worst < GAP_FLOOR,
        "a request waited {worst:?} behind the stopped supervisor"
    );
    // The agent is polled again once the supervisor answers, and answers a prompt.
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"after the stop","idempotencyKey":"after-stop"}),
    );
    client.wait_state(&pane, "idle");
    assert!(client.pane(&pane)["agent"]["sessionId"].is_string());
}

/// A pane that is created while the supervisor is stopped asks it for the process, and that wait
/// is off the lock too (ADR 0126): the reply waits, the other connections do not.
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_a_pane_starts() {
    let rig = Rig::new();
    let mut client = rig.client();
    let (workspace, _) = client.create(&rig);
    let mut other = rig.client();
    let mut creator = rig.client();

    let mut created = None;
    let worst = worst_status_latency_while_the_supervisor_is_stopped(&rig, &mut other, || {
        created = Some(thread::spawn(move || {
            creator.call(
                "pane.create",
                json!({"workspaceId":workspace,"mode":"terminal",
                "idempotencyKey":"created-while-stopped"}),
            )
        }));
    });

    assert!(
        worst < GAP_FLOOR,
        "a request waited {worst:?} behind the pane that was starting"
    );
    // The pane exists whatever happened to its first start, and gets its process once the
    // supervisor answers again: the tick starts it, or the reconciliation of the new link does.
    let pane = created.unwrap().join().unwrap()["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_until(
        "the pane started while the supervisor was stopped has a process",
        || !other.pane(&pane)["pid"].is_null(),
    );
}

/// A prompt is delivered to the agent's process page by page; each page waits for the
/// supervisor off the lock too (ADR 0126).
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_a_prompt_is_delivered() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let mut other = rig.client();

    let worst = worst_status_latency_while_the_supervisor_is_stopped(&rig, &mut other, || {
        client.call(
            "pane.prompt",
            json!({"paneId":pane,"text":"while stopped","idempotencyKey":"prompt-while-stopped"}),
        );
    });

    assert!(
        worst < GAP_FLOOR,
        "a request waited {worst:?} behind the delivery of a prompt"
    );
    // The prompt is delivered once the supervisor answers again, and the agent answers it.
    client.wait_state(&pane, "idle");
    wait_until("the prompt reached the agent", || {
        support::transcript_items(&mut client, &pane)
            .iter()
            .any(|message| message["role"] == "user" && message["text"] == "while stopped")
    });
}

/// The user's skill `name`, which an agent gave a folder of its own, and the folder of the skill.
fn skill_with_a_folder(client: &mut Client, name: &str) -> std::path::PathBuf {
    let made = client.call("skills.create", skill(name));
    let folder = std::path::PathBuf::from(made["skill"]["path"].as_str().unwrap());
    fs::create_dir_all(folder.join("scripts/deep")).unwrap();
    fs::write(folder.join("scripts/deep/run.sh"), "true\n").unwrap();
    folder
}

fn skill(name: &str) -> Value {
    json!({"name":name,"description":"Reviews a change.","idempotencyKey":format!("create-{name}")})
}

/// A skill's folder holds whatever somebody put there, so its removal takes as long as that does.
#[test]
fn removing_the_folder_of_a_skill_holds_back_nobody_else() {
    let rig = Rig::new();
    let mut asker = rig.client();
    let folder = skill_with_a_folder(&mut asker, "review");
    let delete = json!({"name":"review","idempotencyKey":"delete"});

    let reply = reply_after_the_others(&rig, &mut asker, "skills.delete", delete.clone());

    assert_eq!(reply["result"], json!({"name":"review","removed":true}));
    assert!(!folder.exists());
    // The same request again has the same answer, and a skill of that name can be made again.
    assert_eq!(asker.call("skills.delete", delete), reply["result"]);
    let mut again = skill("review");
    again["idempotencyKey"] = json!("create-again");
    asker.call("skills.create", again);
    assert!(folder.is_dir());
}

/// What anybody wrote into the folder while it is removed would go with it.
#[test]
fn a_skill_being_removed_is_changed_by_nobody_else() {
    let rig = Rig::new();
    let (mut asker, mut other) = (rig.client(), rig.client());
    let folder = skill_with_a_folder(&mut asker, "review");
    let read = asker.call("skills.read", json!({"name":"review"}));

    let gate = Gate::close(&rig, "skills.delete");
    let delete = asker.send(
        "skills.delete",
        json!({"name":"review","idempotencyKey":"delete"}),
    );
    gate.wait_for(1);
    let mut make = skill("review");
    make["idempotencyKey"] = json!("make");
    let changes = [
        ("skills.create", make),
        (
            "skills.update",
            json!({"name":"review","content":read["content"],
                "baseRevision":read["skill"]["revision"],"idempotencyKey":"update"}),
        ),
        (
            "skills.delete",
            json!({"name":"review","idempotencyKey":"another-delete"}),
        ),
    ];
    // The connection that asked goes on as the others do.
    for client in [&mut asker, &mut other] {
        for (method, params) in &changes {
            let reply = client.request(method, params.clone());
            assert_eq!(reply["error"]["data"]["kind"], "stale_version", "{reply}");
        }
    }
    other.call("skills.create", skill("another"));
    assert!(folder.join("scripts/deep/run.sh").exists());
    drop(gate);

    let reply = asker.wait(delete);
    assert_eq!(reply["result"]["removed"], true, "{reply}");
    assert!(!folder.exists());
}
