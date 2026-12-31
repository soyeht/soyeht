//! The turn that answers the continuation package of a harness switch: the switch is done when
//! the new agent takes the package, and what follows is a turn of the pane like any other.

use super::*;

/// The turn ends only when the test releases it, after a first sign of the agent.
const HELD: &str = HELD_TURN;
const HELD_REPLY: &str = "Resumed after the quiet interval";
/// The agent works on the package without a sign of it: usage and a command list, no output.
const NO_SIGN: &str = "silent-no-output";
/// The prompts that wait when the person switches.
pub(super) const WAITING: [&str; 2] = ["first-waiting", "second-waiting"];
const DONE: &str = "pane.harness_switch_done";
const FAILED: &str = "pane.harness_switch_failed";
const TIME_IS_OVER: &str = "test-harness-switch-time-is-over";

/// A pane of the test agent with one turn behind it, so that a switch hands a package over, which
/// the next agent answers as `script` says.
fn handover(script: &str) -> (Rig, Client, String) {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    rig.install_switch_harnesses();
    let next = rig.path.join("next-native");
    fs::create_dir_all(&next).unwrap();
    fs::write(next.join("first-turn"), script).unwrap();
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"before-switch","idempotencyKey":"before-switch"}),
    );
    client.wait_state(&pane, "idle");
    (rig, client, pane)
}

fn switch_params(pane: &str) -> Value {
    json!({"paneId":pane,"harness":"next-agent","idempotencyKey":"switch"})
}

/// Switches the pane, which must succeed, and returns the new session.
fn switch(client: &mut Client, pane: &str) -> String {
    let result = client.call("pane.harness.switch", switch_params(pane));
    assert_eq!(result["toHarness"], "next-agent");
    result["newSessionId"].as_str().unwrap().to_owned()
}

/// Starts the next agent with `arguments` too, from its next start on.
fn give_the_next_agent(rig: &Rig, arguments: &[&str]) {
    let mut harnesses: Value =
        serde_json::from_slice(&fs::read(rig.path.join("harnesses.json")).unwrap()).unwrap();
    let next = harnesses
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == "next-agent")
        .unwrap();
    next["args"]
        .as_array_mut()
        .unwrap()
        .extend(arguments.iter().map(|argument| json!(argument)));
    rig.write_harnesses(&harnesses);
}

/// Lets the turn that runs `HELD` in `session` go on to its end.
fn release(rig: &Rig, session: &str) {
    let marker = format!("next-native/{HELD}-{session}.release");
    fs::write(rig.path.join(marker), b"go on").unwrap();
}

/// Waits until the new agent has begun on the package as `script`.
fn wait_until_begun(rig: &Rig, script: &str) {
    let next = rig.path.join("next-native");
    wait_until("the new agent to receive the package", || {
        fs::read_dir(&next).unwrap().flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(&format!("{script}-")) && name.ends_with(".started")
        })
    });
}

pub(super) fn queue_texts(client: &mut Client, pane: &str) -> Vec<String> {
    client.call("pane.queue.list", json!({"paneId":pane,"limit":64}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["text"].as_str().unwrap().to_owned())
        .collect()
}

/// How many turns of the pane have ended, by the reason they ended for.
fn ended(rig: &Rig, reason: &str) -> u64 {
    rig.database_probe()
        .event_count_by_field("pane.turn_ended", "stopReason", reason)
        .unwrap()
}

/// The one switch that started ended with one event, `end`: the clients show it as starting until
/// then and have no time limit of their own.
fn assert_ended_once(rig: &Rig, end: &str) {
    let probe = rig.database_probe();
    let count = |event: &str| probe.event_count(event).unwrap();
    assert_eq!(count("pane.harness_switch_started"), 1);
    for event in [DONE, FAILED] {
        assert_eq!(count(event), u64::from(event == end), "{event}");
    }
}

/// The pane is back on its original agent, in the same session, and that agent serves a prompt.
fn assert_restored(rig: &Rig, client: &mut Client, pane: &str, before: &Value) {
    assert_ended_once(rig, FAILED);
    let restored = client.pane(pane);
    assert_eq!(restored["agent"]["harness"], "test-agent");
    assert_eq!(restored["agent"]["sessionId"], before["agent"]["sessionId"]);
    assert_eq!(restored["pid"], before["pid"]);
    assert_eq!(restored["agent"]["queuePaused"], false);
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"original-serves","idempotencyKey":"original-serves"}),
    );
    let session = before["agent"]["sessionId"].as_str().unwrap();
    super::harness_switch::wait_for_native_turn(rig, session, "original-serves");
    wait_for_open_processes(rig, 1);
}

/// The lines the engine logged under `event`, as (stage or kind) in their order.
fn logged(rig: &Rig, event: &str, field: &str) -> Vec<String> {
    fs::read_to_string(rig.path.join("engine.log"))
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == event)
        .map(|line| {
            for duration in ["durationMs", "totalMs"] {
                line[duration].as_str().unwrap().parse::<u64>().unwrap();
            }
            line[field].as_str().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn the_switch_is_done_when_the_new_agent_starts_on_the_package_not_when_it_ends() {
    let (rig, _, pane) = handover(HELD);
    let mut client = rig.subscribed_client();
    // The turn does not end before the release below, so an answer to this call is the proof that
    // the switch did not wait for it.
    let session = switch(&mut client, &pane);
    // The event and the answer leave together, the event first: it was read on the way to the answer.
    assert_eq!(client.notifications(DONE).len(), 1);
    let working = client.pane(&pane);
    assert_eq!(working["agent"]["harness"], "next-agent");
    assert_eq!(working["state"], "working");
    let turns_before = ended(&rig, "end_turn");
    assert_eq!(turns_before, 1, "only the turn of the original agent ended");

    // Each stage says how long it took, so a slow switch says what it waited for.
    assert_eq!(
        logged(&rig, "engine.harness_switch_stage", "stage"),
        [
            "candidate_started",
            "initialized",
            "session_created",
            "package_sent",
            "accepted"
        ]
    );

    // The queue behaves as during any turn that runs.
    let queued = client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"asked-meanwhile","idempotencyKey":"asked-meanwhile"}),
    );
    assert_eq!(queued["queued"], true);
    assert_eq!(queue_texts(&mut client, &pane), ["asked-meanwhile"]);

    release(&rig, &session);
    wait_for_transcript(
        &mut client,
        &pane,
        "the queued prompt was not served",
        |item| item["text"] == "Echo: asked-meanwhile",
    );
    let items = transcript_items(&mut client, &pane);
    let position = |what: &str, found: &dyn Fn(&Value) -> bool| {
        let at: Vec<usize> = (0..items.len()).filter(|at| found(&items[*at])).collect();
        assert_eq!(at.len(), 1, "{what} is not there exactly once: {items:?}");
        at[0]
    };
    let marker = position("the marker", &|item| item["kind"] == "handover");
    let reply = position("the reply", &|item| item["text"] == HELD_REPLY);
    let asked = position("the prompt", &|item| {
        item["role"] == "user" && item["text"] == "asked-meanwhile"
    });
    assert!(marker < reply && reply < asked, "{items:?}");
    wait_until("both turns of the new agent to end", || {
        ended(&rig, "end_turn") == turns_before + 2
    });
}

#[test]
fn a_permission_the_new_agent_asks_for_in_its_first_turn_is_asked_of_the_person() {
    let (rig, mut client, pane) = handover("permission");
    switch(&mut client, &pane);
    client.wait_state(&pane, "waiting_for_you");
    let requests = client.section("requests");
    assert_eq!(requests.len(), 1);
    client.call(
        "pane.permission.answer",
        json!({"paneId":pane,"requestId":requests[0]["request"]["requestId"],
            "optionId":"once","idempotencyKey":"answer"}),
    );
    wait_for_transcript(&mut client, &pane, "the answer did not arrive", |item| {
        item["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("Permission result") && text.contains("once"))
    });
    let settled = client.wait_state(&pane, "idle");
    assert_eq!(settled["agent"]["harness"], "next-agent");
    wait_for_open_processes(&rig, 1);
}

#[test]
fn a_file_the_new_agent_reads_in_its_first_turn_is_served() {
    let (rig, mut client, pane) = handover("");
    // By the folder the agent was given: the rig's own spelling has a link in it on macOS.
    let folder = client.pane(&pane)["cwd"].as_str().unwrap().to_owned();
    let note = Path::new(&folder).join("first-turn-note.txt");
    fs::write(&note, "from the workspace").unwrap();
    fs::write(
        rig.path.join("next-native/first-turn"),
        format!("fs-read:{}", note.display()),
    )
    .unwrap();
    switch(&mut client, &pane);
    wait_for_transcript(&mut client, &pane, "the file was not served", |item| {
        item["text"].as_str().is_some_and(|text| {
            text.starts_with("fs/read_text_file") && text.contains("from the workspace")
        })
    });
    assert_eq!(client.pane(&pane)["agent"]["harness"], "next-agent");
}

#[test]
fn a_new_agent_that_refuses_the_package_or_dies_on_it_leaves_the_original_one() {
    for script in ["refuse-generic-error", "auth-expired", "die"] {
        let (rig, mut client, pane) = handover(script);
        let before = client.pane(&pane);
        let failed = client.request("pane.harness.switch", switch_params(&pane));
        assert_eq!(
            failed["error"]["data"]["kind"], "harness_switch_failed",
            "{script}: {failed}"
        );
        let stages = logged(&rig, "engine.harness_switch_stage", "stage");
        assert_eq!(stages.last().unwrap(), "package_sent", "{script}");
        let kinds = logged(&rig, "engine.harness_switch_failed", "kind");
        assert_eq!(kinds, ["harness_unavailable"], "{script}");
        assert_restored(&rig, &mut client, &pane, &before);
    }
}

#[test]
fn a_new_agent_that_gives_no_sign_in_time_leaves_the_original_one() {
    let (rig, mut client, pane) = handover(NO_SIGN);
    let before = client.pane(&pane);
    let request = client.send("pane.harness.switch", switch_params(&pane));
    // The package is with the new agent, which sends usage and a command list and nothing else.
    // None of that is a sign, so the switch is still open when its time is over.
    wait_until_begun(&rig, NO_SIGN);
    fs::write(rig.path.join(TIME_IS_OVER), b"over").unwrap();
    let failed = client.wait(request);
    assert_eq!(
        failed["error"]["data"]["kind"], "harness_switch_failed",
        "{failed}"
    );
    assert_restored(&rig, &mut client, &pane, &before);
}

#[test]
fn a_first_turn_that_outlives_the_time_of_the_switch_goes_on() {
    let (rig, mut client, pane) = handover(HELD);
    let session = switch(&mut client, &pane);
    fs::write(rig.path.join(TIME_IS_OVER), b"over").unwrap();
    // The engine reads the end of the turn on a tick that sees the time as over.
    release(&rig, &session);
    wait_for_transcript(&mut client, &pane, "the turn did not go on", |item| {
        item["text"] == HELD_REPLY
    });
    assert_eq!(
        client.wait_state(&pane, "idle")["agent"]["harness"],
        "next-agent"
    );
    assert_ended_once(&rig, DONE);
}

#[test]
fn the_commands_the_new_agent_announces_at_start_up_are_the_panes() {
    let (rig, mut client, pane) = handover(HELD);
    // Announced once, before the answer that names the session: the earliest a list can come.
    give_the_next_agent(&rig, &["--updates-around-results"]);

    let session = switch(&mut client, &pane);
    let commands = client.call("pane.commands.list", json!({"paneId":pane}));
    assert!(
        commands["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|command| command["name"] == "fake-status"),
        "the command list was lost: {commands}"
    );
    release(&rig, &session);
    client.wait_state(&pane, "idle");
}

/// Queues two prompts behind a turn that runs, so that the package of the switch takes in those with
/// no files. The second has `attachments`.
fn queue_two_behind_a_turn(client: &mut Client, pane: &str, attachments: &Value) {
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"slow","idempotencyKey":"active"}),
    );
    client.wait_state(pane, "working");
    for text in WAITING {
        let mut prompt = json!({"paneId":pane,"text":text,"idempotencyKey":text});
        if text == WAITING[1] && !attachments.is_null() {
            prompt["attachments"] = attachments.clone();
        }
        let queued = client.call("pane.prompt", prompt);
        assert_eq!(queued["queued"], true);
    }
}

/// The same, and switches.
pub(super) fn switch_with_two_waiting(client: &mut Client, pane: &str) -> String {
    queue_two_behind_a_turn(client, pane, &Value::Null);
    switch(client, pane)
}

/// The places of the user rows that say `text`.
pub(super) fn asked_at(items: &[Value], text: &str) -> Vec<usize> {
    (0..items.len())
        .filter(|at| items[*at]["role"] == "user" && items[*at]["text"] == text)
        .collect()
}

/// What a client shows of the two prompts, which reads the queue and then the transcript: each is
/// in one of them. Returns the queue and the transcript it read.
fn assert_both_on_screen(client: &mut Client, pane: &str) -> (Vec<String>, Vec<Value>) {
    let queue = queue_texts(client, pane);
    let items = transcript_items(client, pane);
    for text in WAITING {
        let rows = asked_at(&items, text).len();
        assert!(rows <= 1, "{text} has {rows} rows: {items:?}");
        assert!(
            rows == 1 || queue.iter().any(|waiting| waiting == text),
            "{text} is nowhere: {queue:?} {items:?}"
        );
    }
    (queue, items)
}

/// Contract 04, R17: the prompts that a switch gives to the new agent inside the package have their
/// rows from the commit that takes them out of the queue. One with files stays in the queue, for a
/// package is text only, and runs with them after the package.
#[test]
fn the_prompts_in_the_package_are_on_screen_at_every_moment_of_the_switch() {
    let (rig, mut client, pane) = handover(HELD);
    let notes = json!([{"kind":"text","name":"notes.md","mimeType":"text/markdown","bytes":"9",
        "data":STANDARD.encode("# Notes\n\n")}]);
    queue_two_behind_a_turn(&mut client, &pane, &notes);
    let mut reader = rig.client();
    let request = client.send("pane.harness.switch", switch_params(&pane));
    eventually("the switch did not commit", || {
        let (_, items) = assert_both_on_screen(&mut reader, &pane);
        if items.iter().any(|item| item["kind"] == "handover") {
            Ok(())
        } else {
            Err(format!("{items:?}"))
        }
    });
    let switched = client.wait(request);
    let session = switched["result"]["newSessionId"].as_str().unwrap();

    // The new agent works on the first: it left the queue, and stands after the marker.
    let (queue, items) = assert_both_on_screen(&mut reader, &pane);
    assert_eq!(queue, WAITING[1..]);
    let marker = items.iter().position(|item| item["kind"] == "handover");
    let first = asked_at(&items, WAITING[0])[0];
    assert!(marker.unwrap() < first, "{items:?}");

    release(&rig, session);
    wait_for_transcript(&mut client, &pane, "the turn did not go on", |item| {
        item["text"] == HELD_REPLY
    });
    wait_for_transcript(&mut client, &pane, "the second did not run", |item| {
        item["text"] == WAITING[1]
    });
    client.wait_state(&pane, "idle");
    let (queue, items) = assert_both_on_screen(&mut reader, &pane);
    assert!(queue.is_empty(), "{queue:?}");
    let reply = items.iter().position(|item| item["text"] == HELD_REPLY);
    let second = asked_at(&items, WAITING[1])[0];
    assert!(reply.unwrap() < second, "{items:?}");
    let files = [first, second].map(|at| items[at]["attachments"].as_array().map_or(0, Vec::len));
    assert_eq!(files, [0, 1], "{items:?}");
}

/// Waits until the queue holds the two prompts again, in their order, and waits for the person.
pub(super) fn wait_for_the_prompts_back(client: &mut Client, pane: &str) {
    eventually("the prompts did not come back", || {
        let queue = client.call("pane.queue.list", json!({"paneId":pane,"limit":64}));
        let texts: Vec<&str> = queue["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["text"].as_str().unwrap())
            .collect();
        if texts == WAITING && queue["paused"] == true {
            Ok(())
        } else {
            Err(queue.to_string())
        }
    });
}

/// The two prompts are in the waiting list again and keep the one row the switch wrote. The row
/// does not name its prompt: a client hides a waiting prompt that a row names.
pub(super) fn assert_back_with_their_rows(client: &mut Client, pane: &str) -> Vec<Value> {
    let (queue, items) = assert_both_on_screen(client, pane);
    assert_eq!(queue, WAITING);
    for text in WAITING {
        let rows = asked_at(&items, text);
        assert_eq!(rows.len(), 1, "{text}: {items:?}");
        assert!(items[rows[0]]["promptId"].is_null(), "{items:?}");
    }
    items
}

/// Gives the queue back and waits until the new agent has answered both prompts, once each.
pub(super) fn resume_and_wait_for_both(client: &mut Client, pane: &str) {
    client.call(
        "pane.queue.resume",
        json!({"paneId":pane,"idempotencyKey":"resume"}),
    );
    wait_for_transcript(client, pane, "the prompts did not run", |item| {
        item["text"] == "Echo: second-waiting"
    });
    let items = transcript_items(client, pane);
    for text in WAITING {
        assert_eq!(
            asked_at(&items, text).len(),
            1,
            "{text} is not in the transcript once: {items:?}"
        );
        let answer = format!("Echo: {text}");
        assert!(items.iter().any(|item| item["text"] == *answer));
    }
}

#[test]
fn the_prompts_in_the_package_come_back_when_the_first_turn_fails() {
    let (rig, mut client, pane) = handover("fail-after-output");
    switch_with_two_waiting(&mut client, &pane);
    wait_for_the_prompts_back(&mut client, &pane);
    let failed = client.pane(&pane);
    assert_eq!(failed["agent"]["harness"], "next-agent");
    let said = assert_back_with_their_rows(&mut client, &pane);
    assert!(said.iter().any(|item| item["text"] == "Started on it."));
    assert_eq!(ended(&rig, "error"), 1);
    // The switch was over before the turn failed, so its failure is the turn's alone.
    assert_ended_once(&rig, DONE);
    resume_and_wait_for_both(&mut client, &pane);
}

/// The new agent asks for sign-in in its first turn: the prompts wait for it with the rows they
/// have, and the notice that explains the wait comes once, after them.
#[test]
fn the_prompts_in_the_package_wait_with_the_notice_when_the_first_turn_asks_for_sign_in() {
    let (rig, mut client, pane) = handover("auth-expired-with-chunk");
    switch_with_two_waiting(&mut client, &pane);
    wait_for_the_prompts_back(&mut client, &pane);
    let items = assert_back_with_their_rows(&mut client, &pane);
    let notices: Vec<usize> = (0..items.len())
        .filter(|at| {
            let text = items[*at]["text"].as_str().unwrap_or_default();
            text.starts_with("Sign-in is required")
        })
        .collect();
    assert_eq!(notices.len(), 1, "{items:?}");
    assert!(asked_at(&items, WAITING[1])[0] < notices[0], "{items:?}");
    assert_ended_once(&rig, DONE);
}

#[test]
fn the_prompts_in_the_package_come_back_when_the_agent_is_lost_in_the_first_turn() {
    let (mut rig, mut client, pane) = handover(HELD);
    switch_with_two_waiting(&mut client, &pane);
    assert!(queue_texts(&mut client, &pane).is_empty());
    drop(client);
    rig.kill_engine();
    rig.restart_ptyd();
    rig.start();
    let mut client = rig.client();
    wait_for_the_prompts_back(&mut client, &pane);
    assert_eq!(client.pane(&pane)["agent"]["harness"], "next-agent");
    assert_ended_once(&rig, DONE);
    wait_until("the agent to start again", || client.agent_started(&pane));
    resume_and_wait_for_both(&mut client, &pane);
}

/// The agent that keeps its sessions in `folder` was given the conversation without `texts`, which
/// waited in the queue then, and ran each of them once in `session`. Returns what it was given.
pub(super) fn assert_each_ran_once_after_the_package(
    rig: &Rig,
    (folder, session): (&str, &str),
    texts: &[&str],
) -> String {
    let file = rig.path.join(folder).join(format!("{session}.json"));
    eventually("the prompts did not run once each", || {
        let saved: Value = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let asked: Vec<&str> = saved["history"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|turn| turn[0].as_str())
            .collect();
        let (package, prompts) = asked.split_first().ok_or("nothing ran")?;
        assert!(package.contains("[last messages]"), "{package}");
        for text in texts {
            assert!(!package.contains(text), "{text} is delivered: {package}");
        }
        if prompts == texts {
            Ok((*package).to_owned())
        } else {
            Err(format!("{prompts:?}"))
        }
    })
}

#[test]
fn a_second_switch_does_not_give_the_prompts_that_came_back_as_delivered() {
    let (rig, mut client, pane) = handover("fail-after-output");
    switch_with_two_waiting(&mut client, &pane);
    wait_for_the_prompts_back(&mut client, &pane);
    // The pane is busy until the engine has closed the process that the first switch left. A refused
    // request is not recorded, so the same key asks anew.
    let again = eventually("the pane did not take a second switch", || {
        let answer = client.request(
            "pane.harness.switch",
            json!({"paneId":pane,"harness":"chunked-agent","idempotencyKey":"again"}),
        );
        match answer.get("error") {
            None => Ok(answer["result"].clone()),
            Some(error) if error["data"]["kind"] == "pane_busy" => Err(error.to_string()),
            Some(error) => panic!("{error}"),
        }
    });
    client.wait_state(&pane, "idle");
    // The person's hold stays, so the prompts are not in the package either as waiting ones.
    assert_back_with_their_rows(&mut client, &pane);
    resume_and_wait_for_both(&mut client, &pane);
    let session = again["newSessionId"].as_str().unwrap();
    assert_each_ran_once_after_the_package(&rig, ("chunked-native", session), &WAITING);
}

#[test]
fn a_session_lost_in_the_first_turn_does_not_give_the_prompts_as_delivered() {
    let (mut rig, mut client, pane) = handover(HELD);
    give_the_next_agent(&rig, &["--load", "missing"]);
    let lost = switch_with_two_waiting(&mut client, &pane);
    drop(client);
    rig.kill_engine();
    rig.restart_ptyd();
    // The package of the lost session is answered like any prompt.
    fs::remove_file(rig.path.join("next-native/first-turn")).unwrap();
    rig.start();
    let mut client = rig.client();
    let mut session = String::new();
    wait_until("a new session in place of the lost one", || {
        let view = client.pane(&pane);
        session = view["agent"]["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        !session.is_empty() && session != lost && view["agent"]["queuePaused"] == true
    });
    let queue = queue_texts(&mut client, &pane);
    assert!(queue.ends_with(&WAITING.map(str::to_owned)), "{queue:?}");
    resume_and_wait_for_both(&mut client, &pane);
    assert_each_ran_once_after_the_package(&rig, ("next-native", &session), &WAITING);
}

#[test]
fn stopping_the_first_turn_ends_it_and_the_pane_stays_on_the_new_agent() {
    let (rig, mut client, pane) = handover(HELD);
    switch(&mut client, &pane);
    client.call(
        "pane.cancel",
        json!({"paneId":pane,"idempotencyKey":"stop"}),
    );
    let stopped = client.wait_state(&pane, "idle");
    assert_eq!(stopped["agent"]["harness"], "next-agent");
    assert_eq!(stopped["agent"]["queuePaused"], false, "nothing waited");
    assert_eq!(ended(&rig, "cancelled"), 1);
    assert_ended_once(&rig, DONE);
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"after-the-stop","idempotencyKey":"after-the-stop"}),
    );
    wait_for_transcript(
        &mut client,
        &pane,
        "the next prompt was not served",
        |item| item["text"] == "Echo: after-the-stop",
    );
}

#[test]
fn an_engine_restart_during_the_first_turn_keeps_the_new_agent_and_its_turn() {
    let (mut rig, mut client, pane) = handover(HELD);
    let session = switch(&mut client, &pane);
    let pid = client.pane(&pane)["pid"].clone();
    drop(client);
    rig.kill_engine();
    rig.start();
    let mut client = rig.client();
    let recovered = client.wait_state(&pane, "working");
    assert_eq!(recovered["agent"]["harness"], "next-agent");
    assert_eq!(recovered["agent"]["sessionId"], *session);
    assert_eq!(recovered["pid"], pid);
    release(&rig, &session);
    wait_for_transcript(&mut client, &pane, "the turn was not followed", |item| {
        item["text"] == HELD_REPLY
    });
    client.wait_state(&pane, "idle");
    assert_ended_once(&rig, DONE);
    wait_for_open_processes(&rig, 1);
}

#[test]
fn an_engine_restart_before_the_first_sign_restores_the_original_agent() {
    let (mut rig, mut client, pane) = handover(NO_SIGN);
    let before = client.pane(&pane);
    client.send("pane.harness.switch", switch_params(&pane));
    wait_until_begun(&rig, NO_SIGN);
    drop(client);
    rig.kill_engine();
    rig.start();
    let mut client = rig.client();
    client.wait_state(&pane, "idle");
    assert_restored(&rig, &mut client, &pane, &before);
}
