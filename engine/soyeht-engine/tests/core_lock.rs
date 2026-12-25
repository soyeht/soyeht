//! Terminal output keeps flowing while a slow external source blocks (ADR 0079).
//! The fixture is a POSIX shell script that waits until the test lets it go, so the check runs
//! where there is a shell; the lock rule itself is the same on every system.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/disk_gate.rs"]
mod disk_gate;
#[path = "support/holds.rs"]
mod holds;
mod support;

use disk_gate::{Gate, reply_after_the_others};
use holds::{Holds, HostStoodStill, MEASURE, TICK, in_a_quiet_window, request};
use serde_json::{Value, json};
use soyeht_platform::testing::Held;
use soyeht_protocol::event;
use std::{fs, path::Path, process::Command, thread, time::Duration};
use support::{Client, Rig, Ticker, wait_until, waits_while_held, write_script};

/// A rig that tells of every hold of the Core lock ([`Holds`]).
fn measured() -> Rig {
    Rig::with_environment(&[MEASURE])
}

/// The agent asks for a file as `prompt` says, its `method` is held at the disk, and the others are
/// served meanwhile. What the agent was told.
fn answer_after_the_others(
    note: &str,
    method: &str,
    prompt: &str,
) -> Result<String, HostStoodStill> {
    let rig = measured();
    let (mut client, pane) = rig.agent();
    // The agent names the file by the folder it was given, which holds no link: the rig's own does
    // on macOS.
    let folder = client.pane(&pane)["cwd"].as_str().unwrap().to_owned();
    let path = Path::new(&folder).join("agent-note.txt");
    fs::write(&path, note).unwrap();
    let text = format!("{prompt}:{}", path.display());
    let holds = Holds::from_now(&rig);
    disk_gate::others_served_during(&rig, method, || {
        let prompt = json!({"paneId":pane,"text":text,"idempotencyKey":"file"});
        client.call("pane.prompt", prompt)
    });
    let short = holds.all_short(&[request("pane.prompt"), TICK]);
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
    short.map(|()| format!("{told}\n{}", fs::read_to_string(&path).unwrap()))
}

/// A write is flushed twice before it is done, which takes as long as the disk needs.
#[test]
fn the_write_of_an_agent_holds_back_nobody_else() {
    let told =
        in_a_quiet_window(|| answer_after_the_others("before\n", "fs/write_text_file", "fs-write"));
    assert_eq!(told, "fs/write_text_file: {}\nattacker\n");
}

/// Where the path of the write leads is asked of the disk too, before the write is decided.
#[test]
fn the_lookup_of_the_file_an_agent_writes_holds_back_nobody_else() {
    let told =
        in_a_quiet_window(|| answer_after_the_others("before\n", "agent.file_lookup", "fs-write"));
    assert_eq!(told, "fs/write_text_file: {}\nattacker\n");
}

#[test]
fn the_read_of_an_agent_holds_back_nobody_else() {
    let told =
        in_a_quiet_window(|| answer_after_the_others("before\n", "fs/read_text_file", "fs-read"));
    let read = "fs/read_text_file: {\"content\":\"before\\n\"}\nbefore\n";
    assert_eq!(told, read);
}

/// Before ADR 0079 the engine held its Core lock for as long as a usage source took, and no
/// terminal output reached any client. This one does not answer until the test lets it go; the
/// engine gives up on it by itself after 15 seconds, so the end of the refresh is checked too.
#[test]
fn terminal_output_keeps_flowing_while_a_usage_source_blocks() {
    in_a_quiet_window(output_flows_while_a_usage_source_blocks);
}

fn output_flows_while_a_usage_source_blocks() -> Result<(), HostStoodStill> {
    let rig = measured();
    let marker = rig.path.join("test-hold-usage");
    fs::create_dir_all(rig.usage_readers()).unwrap();
    write_script(
        &rig.usage_readers().join("second-source"),
        &format!("#!/bin/sh\n{}\n", waits_while_held(&marker, "source")),
    );
    let mut client = rig.client();
    let (_, pane) = client.create(&rig);
    let ticker = Ticker::start(&rig, &mut client, &pane);

    let source = Held::at(marker).unwrap();
    let holds = Holds::from_now(&rig);
    let refresh = thread::spawn({
        let mut caller = rig.client();
        move || {
            caller.request(
                "usage.refresh",
                json!({"provider":"codex","idempotencyKey":"slow-usage"}),
            )
        }
    });
    wait_until("the usage source is read", || source.reached("source"));
    // Terminal output, and the requests of another connection.
    ticker.assert_flowing(&mut client);
    assert!(
        !refresh.is_finished(),
        "nothing came before the usage source ended"
    );
    let short = holds.all_short(&[request("usage.refresh"), TICK]);
    drop(source);
    ticker.finish();
    let reply = refresh.join().unwrap();
    assert!(reply.get("error").is_none(), "{reply}");
    assert_eq!(reply["result"]["providers"][0]["state"], "unavailable");
    short
}

/// How many requests must be answered while the engine waits for the stopped supervisor, and the
/// pause between them. They take one of the five seconds such a wait lasts
/// (`soyeht_ptyd::client::IO_TIMEOUT`), so a host that stalls has the other four.
const ANSWERS: usize = 20;
const BETWEEN: Duration = Duration::from_millis(50);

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

/// Asks for the status until `ended`, at most [`ANSWERS`] times; how many were answered before it.
fn answers_before(other: &mut Client, ended: impl Fn(&Client) -> bool) -> usize {
    for answered in 0..ANSWERS {
        assert!(other.call("engine.status", json!({}))["generation"].is_number());
        if ended(other) {
            return answered;
        }
        thread::sleep(BETWEEN);
    }
    ANSWERS
}

/// Stops the supervisor and proves that another connection's requests go on while the engine
/// waits for it, twice: for the answer to the call in flight, until that call times out and the
/// link is lost, and then for the welcome to a new connection, until that attempt fails. The
/// engine's own reads are waiting meanwhile, and so is whatever `meanwhile` starts once the
/// supervisor is stopped. An engine that waited with the Core lock held (it did, before ADR 0117)
/// answers next to nothing before the end of each wait, however long the host makes it. A single
/// shorter wait would let all of them pass, so no hold of the lock may be long either: not the one
/// that takes `asked`, the request of `meanwhile`, nor a turn of the tick.
fn requests_go_on_while_the_supervisor_is_stopped(
    rig: &Rig,
    asked: Option<&str>,
    meanwhile: impl FnOnce(),
) -> Result<(), HostStoodStill> {
    let mut other = rig.subscribed_client();
    // How often the engine has said that it could not connect: once more when an attempt fails.
    let refusals = || {
        let log = fs::read_to_string(rig.path.join("engine.log")).unwrap();
        log.matches("engine.supervisor_unavailable").count()
    };
    let before = refusals();
    let stopped = Stopped::new(rig.ptyd.id());
    let holds = Holds::from_now(rig);
    meanwhile();
    let lost = |other: &Client| !other.notifications(event::PTYD_LOST).is_empty();
    let answered = answers_before(&mut other, lost);
    assert_eq!(
        answered, ANSWERS,
        "requests waited behind a call to the stopped supervisor"
    );
    wait_until("the call times out", || {
        other.call("engine.status", json!({}));
        lost(&other)
    });
    let answered = answers_before(&mut other, |_| refusals() > before);
    assert_eq!(
        answered, ANSWERS,
        "requests waited behind a connection to the stopped supervisor"
    );
    let expected: Vec<_> = asked.map(request).into_iter().chain([TICK]).collect();
    let short = holds.all_short(&expected);
    drop(stopped);
    short
}

fn prompt_with_a_file(pane: &str) -> Value {
    json!({"paneId":pane,"text":"report-blocks","idempotencyKey":"with-a-file","attachments":[
        {"kind":"text","name":"notes.md","mimeType":"text/markdown","bytes":"9",
            "data":"IyBOb3RlcwoK"}]})
}

/// A message carries up to 20 MiB of files, each flushed before the message is queued.
#[test]
fn writing_the_files_of_a_message_holds_back_nobody_else() {
    in_a_quiet_window(others_go_on_while_files_are_written);
}

fn others_go_on_while_files_are_written() -> Result<(), HostStoodStill> {
    let rig = measured();
    let (mut client, pane) = rig.agent();
    let params = prompt_with_a_file(&pane);
    let holds = Holds::from_now(&rig);
    let reply = disk_gate::reply_after_the_others(&rig, &mut client, "pane.prompt", params);
    let short = holds.all_short(&[request("pane.prompt")]);
    assert_eq!(reply["result"]["queued"], true, "{reply}");
    short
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

/// The parse of a large text, or of one that is not what its language says, takes seconds. The
/// file is opened, typed in and read while its first parse is held.
#[test]
fn the_parse_of_an_open_file_holds_back_nobody() {
    let rig = Rig::new();
    let folder = rig.path.join("parsed");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.rs"), "fn main() {}\n").unwrap();
    let mut client = rig.client();
    let workspace = client.add_workspace(&folder, "parsed");
    let page_of = |client: &mut Client, file: &Value| {
        let params = json!({"fileId":file["fileId"],"fromLine":0,"lineCount":5});
        client.call("file.read", params)
    };

    let file = disk_gate::others_served_during(&rig, "editor.syntax", || {
        let opened = client.open_file(&workspace, "main.rs");
        let author = json!({"actor":{"role":"human_local","client":"runtime-test"},"name":"you"});
        let start = json!({"line":0,"column":0});
        let mut file = opened["file"].clone();
        for (key, text) in ["\n", ";", "use x"].into_iter().enumerate() {
            let params = json!({"fileId":file["fileId"],"baseRevision":file["revision"],
                "author":author,"edits":[{"range":{"start":start,"end":start},"text":text}],
                "idempotencyKey":format!("key-{key}")});
            file = client.call("file.write", params)["file"].clone();
        }
        let page = page_of(&mut client, &file);
        assert_eq!(page["lines"][0]["text"], "use x;");
        assert_eq!(page["lines"][1]["highlights"], json!([]), "no tree yet");
        file
    });

    // A client that reads again is given the colors of the text it typed.
    wait_until("the colors of the last text", || {
        let page = page_of(&mut client, &file);
        let kind = |line: usize| page["lines"][line]["highlights"][0]["kind"].clone();
        kind(0) == "keyword" && kind(1) == "keyword"
    });
}

#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_that_do_not_need_it() {
    in_a_quiet_window(requests_go_on_beside_a_terminal);
}

fn requests_go_on_beside_a_terminal() -> Result<(), HostStoodStill> {
    let rig = measured();
    let mut client = rig.client();
    let (_, pane) = client.create(&rig);

    let short = requests_go_on_while_the_supervisor_is_stopped(&rig, None, || {});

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
    short
}

/// An agent polls the supervisor for its output, its terminals and its language servers on every
/// tick (ADR 0119); that wait is off the lock too.
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_an_agent_polls_it() {
    in_a_quiet_window(requests_go_on_while_an_agent_is_polled);
}

fn requests_go_on_while_an_agent_is_polled() -> Result<(), HostStoodStill> {
    let rig = measured();
    let (mut client, pane) = rig.agent();

    let short = requests_go_on_while_the_supervisor_is_stopped(&rig, None, || {});

    // The agent is polled again once the supervisor answers, and answers a prompt.
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"after the stop","idempotencyKey":"after-stop"}),
    );
    client.wait_state(&pane, "idle");
    assert!(client.pane(&pane)["agent"]["sessionId"].is_string());
    short
}

/// A pane that is created while the supervisor is stopped asks it for the process, and that wait
/// is off the lock too (ADR 0126): the reply waits, the other connections do not.
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_a_pane_starts() {
    in_a_quiet_window(requests_go_on_while_a_pane_starts);
}

fn requests_go_on_while_a_pane_starts() -> Result<(), HostStoodStill> {
    let rig = measured();
    let mut client = rig.client();
    let (workspace, _) = client.create(&rig);
    let mut other = rig.client();
    let mut creator = rig.client();

    let mut created = None;
    let short = requests_go_on_while_the_supervisor_is_stopped(&rig, Some("pane.create"), || {
        created = Some(thread::spawn(move || {
            creator.call(
                "pane.create",
                json!({"workspaceId":workspace,"mode":"terminal",
                "idempotencyKey":"created-while-stopped"}),
            )
        }));
    });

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
    short
}

/// A prompt is delivered to the agent's process page by page; each page waits for the
/// supervisor off the lock too (ADR 0126).
#[test]
fn a_supervisor_that_stops_answering_does_not_stall_requests_while_a_prompt_is_delivered() {
    in_a_quiet_window(requests_go_on_while_a_prompt_is_delivered);
}

fn requests_go_on_while_a_prompt_is_delivered() -> Result<(), HostStoodStill> {
    let rig = measured();
    let (mut client, pane) = rig.agent();

    let short = requests_go_on_while_the_supervisor_is_stopped(&rig, Some("pane.prompt"), || {
        client.call(
            "pane.prompt",
            json!({"paneId":pane,"text":"while stopped","idempotencyKey":"prompt-while-stopped"}),
        );
    });

    // The prompt is delivered once the supervisor answers again, and the agent answers it.
    client.wait_state(&pane, "idle");
    wait_until("the prompt reached the agent", || {
        support::transcript_items(&mut client, &pane)
            .iter()
            .any(|message| message["role"] == "user" && message["text"] == "while stopped")
    });
    short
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

/// The limit on a hold is a time, and a host that stands still makes any time long. The probe of
/// [`Holds`] tells that from a wait of the engine's.
#[test]
fn a_long_hold_is_a_fault_unless_the_host_stood_still_through_it() {
    use holds::{Stall, Verdict, judge};
    let ms = Duration::from_millis;
    let still = |from, to| Stall {
        from: ms(from),
        to: ms(to),
        still: ms(to - from),
    };
    // Each hold ends at 10 s.
    let hold = |held, disk, stalls: &[Stall]| judge(ms(10_000), ms(held), ms(disk), stalls);
    assert_eq!(hold(499, 0, &[]), Verdict::Short);
    assert_eq!(hold(5_000, 4_600, &[]), Verdict::Short);
    assert_eq!(hold(1_000, 0, &[]), Verdict::TooLong);
    let explained = [still(9_100, 9_800)];
    assert_eq!(hold(1_000, 0, &explained), Verdict::HostStoodStill);
    let together = [still(9_100, 9_400), still(9_500, 9_800)];
    assert_eq!(hold(1_000, 0, &together), Verdict::HostStoodStill);
    // One before the hold, one that is too short, and one with too little of it in the hold.
    for other in [
        still(7_000, 8_900),
        still(9_100, 9_500),
        still(8_000, 9_300),
    ] {
        assert_eq!(hold(1_000, 0, &[other]), Verdict::TooLong);
    }
}

#[test]
fn a_run_the_host_stood_still_through_is_made_again_and_never_passes() {
    let stalled = || HostStoodStill("a hold".into());
    let mut runs = 0;
    let shown = in_a_quiet_window(|| {
        runs += 1;
        if runs == 1 { Err(stalled()) } else { Ok(runs) }
    });
    assert_eq!(shown, 2);

    let mut runs = 0;
    let never = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        in_a_quiet_window(|| -> Result<(), _> {
            runs += 1;
            Err(stalled())
        });
    }));
    let said = *never.unwrap_err().downcast::<String>().unwrap();
    assert!(said.contains("never gave a quiet window"), "{said}");
    assert_eq!(runs, holds::TRIES);
}
