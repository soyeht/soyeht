//! The turn that answers the continuation package of a harness switch: the switch is done when
//! the new agent takes the package, and what follows is a turn of the pane like any other.

use super::*;

/// The turn ends only when the test releases it, after a first sign of the agent.
const HELD: &str = "quiet-then-resume";
const HELD_REPLY: &str = "Resumed after the quiet interval";
/// The agent works on the package without a sign of it: usage and a command list, no output.
const NO_SIGN: &str = "silent-no-output";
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

fn queue_texts(client: &mut Client, pane: &str) -> Vec<String> {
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
    let mut harnesses: Value =
        serde_json::from_slice(&fs::read(rig.path.join("harnesses.json")).unwrap()).unwrap();
    let next = harnesses
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == "next-agent")
        .unwrap();
    // Announced once, before the answer that names the session: the earliest a list can come.
    next["args"]
        .as_array_mut()
        .unwrap()
        .push(json!("--updates-around-results"));
    rig.write_harnesses(&harnesses);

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

/// Queues two prompts behind a turn that runs, so that the package of the switch takes them in,
/// and switches.
fn switch_with_two_waiting(client: &mut Client, pane: &str) -> String {
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"slow","idempotencyKey":"active"}),
    );
    client.wait_state(pane, "working");
    for text in ["first-waiting", "second-waiting"] {
        let queued = client.call(
            "pane.prompt",
            json!({"paneId":pane,"text":text,"idempotencyKey":text}),
        );
        assert_eq!(queued["queued"], true);
    }
    switch(client, pane)
}

/// Waits until the queue holds the two prompts again, in their order, and waits for the person.
fn wait_for_the_prompts_back(client: &mut Client, pane: &str) {
    eventually("the prompts did not come back", || {
        let queue = client.call("pane.queue.list", json!({"paneId":pane,"limit":64}));
        let texts: Vec<&str> = queue["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["text"].as_str().unwrap())
            .collect();
        if texts == ["first-waiting", "second-waiting"] && queue["paused"] == true {
            Ok(())
        } else {
            Err(queue.to_string())
        }
    });
}

/// Gives the queue back and waits until the new agent has answered both prompts, once each.
fn resume_and_wait_for_both(client: &mut Client, pane: &str) {
    client.call(
        "pane.queue.resume",
        json!({"paneId":pane,"idempotencyKey":"resume"}),
    );
    wait_for_transcript(client, pane, "the prompts did not run", |item| {
        item["text"] == "Echo: second-waiting"
    });
    let items = transcript_items(client, pane);
    for text in ["first-waiting", "second-waiting"] {
        let asked = items
            .iter()
            .filter(|item| item["role"] == "user" && item["text"] == text)
            .count();
        assert_eq!(asked, 1, "{text} is not in the transcript once: {items:?}");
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
    let said = transcript_items(&mut client, &pane);
    assert!(said.iter().any(|item| item["text"] == "Started on it."));
    assert_eq!(ended(&rig, "error"), 1);
    // The switch was over before the turn failed, so its failure is the turn's alone.
    assert_ended_once(&rig, DONE);
    resume_and_wait_for_both(&mut client, &pane);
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
