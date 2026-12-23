//! The source's side of a move over the wire (contract 26, sections 8.1 to 8.3): the fence and
//! every row of its table, the packing, the commit and the cancel, and a fence that survives a
//! restart. The folders are real git repositories; the agent is the scripted one.

use super::language_and_project_search::decide_folder;
use super::move_check::{agent_over, clone_of_origin, git};
use super::*;
use soyeht_protocol::attachment::attachment_header;

pub(crate) fn prepare(client: &mut Client, pane: &str, id: &str) -> Value {
    client.call(
        "move.prepare",
        json!({"paneId":pane,"moveId":id,"peer":{"engineId":"engine-b","name":"Studio"},
        "idempotencyKey":format!("prepare-{id}-{pane}")}),
    )
}

pub(crate) fn call_error(client: &mut Client, method: &str, params: Value) -> Value {
    let response = client.request(method, params);
    assert!(
        response.get("error").is_some(),
        "{method} answered {response}"
    );
    response["error"].clone()
}

/// `move.updated` of `id` in `state`, once the engine says it.
pub(crate) fn updated(client: &mut Client, id: &str, state: &'static str) -> Value {
    client.wait_for_notification("move.updated", |params| {
        params["moveId"] == id && params["state"] == state
    })
}

pub(crate) fn status(client: &mut Client, id: &str) -> Value {
    client.call("move.status", json!({"moveId":id}))["moves"][0].clone()
}

/// What `harness.list` says of the scripted harness. A move stops an agent that worked, so no step
/// of one changes this (contract 26, section 8.1).
pub(super) fn assert_harness_ready(client: &mut Client, when: &str) {
    let listed = client.call("harness.list", json!({"limit":64}));
    let mut items = listed["items"].as_array().unwrap().iter();
    let item = items.find(|item| item["id"] == "test-agent").unwrap();
    assert_eq!(item["setupState"], "ready", "{when}: {item}");
}

/// The bytes of a part, from the attachment frames the engine sent before its answer.
pub(super) fn part_bytes(
    client: &mut Client,
    id: &str,
    kind: &str,
    index: u64,
) -> (Value, Vec<u8>) {
    client.messages.clear();
    let part = client.call(
        "move.part.get",
        json!({"moveId":id,"artifact":kind,"index":index}),
    );
    let header = attachment_header(part["data"]["attachmentId"].as_str().unwrap()).unwrap();
    let mut bytes = Vec::new();
    for frame in &client.messages {
        if let Frame::Attachment {
            header: found,
            bytes: chunk,
        } = frame
            && *found == header
        {
            bytes.extend_from_slice(chunk);
        }
    }
    (part, bytes)
}

/// Every file outside `.git`, with its bytes: what the source's folder must still hold.
pub(crate) fn files_hash(folder: &Path) -> String {
    let mut entries = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().display().to_string();
                entries.push((relative, fs::read(&path).unwrap()));
            }
        }
    }
    entries.sort();
    let mut digest = Sha256::new();
    for (name, bytes) in entries {
        digest.update(name.as_bytes());
        digest.update(&bytes);
    }
    format!("{:x}", digest.finalize())
}

pub(crate) fn dirty_clone(rig: &Rig, name: &str) -> PathBuf {
    let (_, work) = clone_of_origin(&rig.path.join(name));
    fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    fs::write(work.join("new.txt"), "new\n").unwrap();
    fs::write(work.join(".env"), "SECRET=1\n").unwrap();
    work
}

#[test]
fn prepare_fences_the_pane_and_prepared_carries_a_manifest_the_parts_match() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-prepare");
    let before = files_hash(&work);
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "prepare");

    let started = prepare(&mut client, &pane, "move-one");
    assert_eq!(started, json!({"moveId":"move-one","state":"preparing"}));
    let prepared = updated(&mut client, "move-one", "prepared");
    let manifest = &prepared["manifest"];
    assert_eq!(manifest["branch"], "main");
    assert_eq!(manifest["head"], git(&work, &["rev-parse", "HEAD"]));
    assert_eq!(manifest["pane"]["harness"], "test-agent");
    assert_eq!(manifest["leftBehind"]["secret"]["names"], json!([".env"]));
    assert_eq!(prepared["peer"]["name"], "Studio");
    let kinds: Vec<_> = manifest["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|artifact| artifact["kind"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, ["git", "transcript"]);

    // The pane carries the move, its agent is stopped and the fence is in its words.
    let view = client.pane(&pane);
    assert_eq!(view["move"]["state"], "prepared");
    assert_eq!(view["move"]["peer"]["name"], "Studio");
    assert_eq!(view["state"], "dead");
    assert_eq!(view["phrase"], "Moving to Studio");
    // A carrier that missed `move.updated` reads the manifest from `move.status`; the snapshot's
    // section leaves it out.
    let reported = status(&mut client, "move-one");
    assert_eq!(reported["state"], "prepared");
    assert_eq!(reported["manifest"], *manifest);
    let listed = client.section("moves");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].get("manifest").is_none());

    // Every part is what the manifest says, and the whole is what the manifest says.
    for artifact in manifest["artifacts"].as_array().unwrap() {
        let mut whole = Sha256::new();
        let hashes = artifact["partHashes"].as_array().unwrap();
        assert_eq!(artifact["parts"], hashes.len());
        for (index, hash) in hashes.iter().enumerate() {
            let (part, bytes) = part_bytes(
                &mut client,
                "move-one",
                artifact["kind"].as_str().unwrap(),
                index as u64,
            );
            assert_eq!(part["sha256"], *hash);
            assert_eq!(
                format!("{:x}", Sha256::digest(&bytes)),
                hash.as_str().unwrap()
            );
            whole.update(&bytes);
        }
        assert_eq!(
            format!("{:x}", whole.finalize()),
            artifact["sha256"].as_str().unwrap()
        );
    }
    let missing = call_error(
        &mut client,
        "move.part.get",
        json!({"moveId":"move-one","artifact":"git","index":99}),
    );
    assert_eq!(missing["data"]["kind"], "invalid_params");

    // The source's folder is as it was, to the byte.
    assert_eq!(files_hash(&work), before);
    assert_eq!(git(&work, &["status", "--porcelain"]).lines().count(), 3);
    assert!(!git(&work, &["for-each-ref", "refs/soyeht/move/move-one"]).is_empty());
}

#[test]
fn a_fenced_pane_answers_every_row_of_the_table() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-table");
    let mut client = rig.subscribed_client();
    let (workspace, pane) = agent_over(&rig, &mut client, &work, "table");
    prepare(&mut client, &pane, "move-table");
    updated(&mut client, "move-table", "prepared");

    let busy = |client: &mut Client, method: &str, params: Value| {
        let error = call_error(client, method, params);
        assert_eq!(error["data"]["kind"], "pane_busy", "{method}: {error}");
        assert_eq!(
            error["message"], "This session is moving to Studio.",
            "{method}"
        );
    };
    busy(
        &mut client,
        "pane.prompt",
        json!({"paneId":pane,"text":"hi","idempotencyKey":"t1"}),
    );
    busy(
        &mut client,
        "pane.input",
        json!({"paneId":pane,"bytes":"aGk=","idempotencyKey":"t2"}),
    );
    busy(
        &mut client,
        "pane.config.set",
        json!({"paneId":pane,"configId":"model","value":"model-b","idempotencyKey":"t3"}),
    );
    busy(
        &mut client,
        "pane.draft",
        json!({"paneId":pane,"active":true,"idempotencyKey":"t4"}),
    );
    busy(
        &mut client,
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"t5"}),
    );
    busy(
        &mut client,
        "pane.queue.resume",
        json!({"paneId":pane,"idempotencyKey":"t5a"}),
    );
    busy(
        &mut client,
        "pane.queue.remove",
        json!({"paneId":pane,"promptId":"none","idempotencyKey":"t5b"}),
    );
    // Closing the workspace is not a way round the fence.
    let closed = call_error(
        &mut client,
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"t5c"}),
    );
    assert_eq!(closed["data"]["kind"], "pane_busy");
    let switch = call_error(
        &mut client,
        "pane.harness.switch",
        json!({"paneId":pane,"harness":"next-agent","idempotencyKey":"t6"}),
    );
    assert_eq!(switch["data"]["kind"], "pane_busy");
    // Rename, resize, focus and reading the transcript stay open.
    client.call(
        "pane.rename",
        json!({"paneId":pane,"name":"Renamed","idempotencyKey":"t7"}),
    );
    client.call("pane.focus", json!({"paneId":pane,"idempotencyKey":"t8"}));
    client.call("pane.transcript", json!({"paneId":pane}));
    assert_eq!(client.pane(&pane)["name"], "Renamed");

    // Another agent's message is refused, and its sender is told which pane is moving.
    let (_, sender) = agent_over(&rig, &mut client, &work, "table-sender");
    let mut agent = agent_client(&rig, &sender);
    let error = call_error(
        &mut agent,
        "agent.message",
        json!({"targetPaneId":pane,"text":"hello","idempotencyKey":"t9"}),
    );
    assert_eq!(error["data"]["kind"], "pane_busy");
    assert_eq!(error["message"], "Renamed is moving to another computer");
}

#[test]
fn the_fence_holds_across_a_restart_and_a_cancel_gives_the_session_back() {
    let mut rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-restart");
    let before = files_hash(&work);
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "restart");
    let session = client.pane(&pane)["agent"]["sessionId"].clone();
    prepare(&mut client, &pane, "move-restart");
    updated(&mut client, "move-restart", "prepared");
    let generation = client.pane(&pane)["generation"].clone();

    rig.kill_engine();
    rig.start();
    let mut client = rig.subscribed_client();
    // Give the recovery of a restarted engine time to do what it does to a pane it finds.
    thread::sleep(Duration::from_secs(2));
    let view = client.pane(&pane);
    assert_eq!(view["move"]["state"], "prepared");
    assert_eq!(view["state"], "dead");
    assert_eq!(
        view["generation"], generation,
        "a fenced agent was recovered: {view}"
    );
    assert_eq!(view["phrase"], "Moving to Studio");
    assert_eq!(status(&mut client, "move-restart")["state"], "prepared");
    assert_harness_ready(&mut client, "after a restart with a fenced pane");
    let error = call_error(
        &mut client,
        "pane.prompt",
        json!({"paneId":pane,"text":"hi","idempotencyKey":"after-restart"}),
    );
    assert_eq!(error["data"]["kind"], "pane_busy");

    let cancelled = client.call(
        "move.cancel",
        json!({"moveId":"move-restart","idempotencyKey":"cancel-restart"}),
    );
    assert_eq!(cancelled["state"], "released");
    assert_harness_ready(&mut client, "after the cancel");
    let resumed = client.wait_state(&pane, "idle");
    assert!(resumed.get("move").is_none_or(Value::is_null), "{resumed}");
    assert_eq!(
        resumed["agent"]["sessionId"], session,
        "the native session is kept"
    );
    assert_eq!(status(&mut client, "move-restart")["state"], "released");
    assert!(client.section("moves").is_empty());
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"back","idempotencyKey":"after-release"}),
    );
    assert_eq!(files_hash(&work), before);
}

#[test]
fn commit_makes_the_record_and_a_committed_move_is_cancelled_only_by_the_target_or_the_lease() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-commit");
    let before = files_hash(&work);
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "commit");
    prepare(&mut client, &pane, "move-commit");
    updated(&mut client, "move-commit", "prepared");
    assert_harness_ready(&mut client, "after the prepare");

    let answer = client.call(
        "move.commit",
        json!({"moveId":"move-commit","idempotencyKey":"commit-1"}),
    );
    assert_eq!(answer["state"], "committing");
    let committed = updated(&mut client, "move-commit", "committed");
    assert_eq!(committed["commitSeq"], "1");
    assert_eq!(client.pane(&pane)["move"]["state"], "committed");
    assert_harness_ready(&mut client, "after the commit, where a move back asks");
    // The note that says these changes moved, and nothing else in the folder changed.
    assert!(!git(&work, &["for-each-ref", "refs/soyeht/moved/move-commit"]).is_empty());
    assert_eq!(files_hash(&work), before);

    let record = call_error(
        &mut client,
        "pane.prompt",
        json!({"paneId":pane,"text":"hi","idempotencyKey":"record-prompt"}),
    );
    assert_eq!(record["message"], "This session moved to Studio.");

    let plain = call_error(
        &mut client,
        "move.cancel",
        json!({"moveId":"move-commit","idempotencyKey":"cancel-plain"}),
    );
    assert_eq!(plain["data"]["kind"], "move_refused");
    assert_eq!(plain["data"]["moveReason"], "already_moved");
    let early = call_error(
        &mut client,
        "move.cancel",
        json!({"moveId":"move-commit","force":true,"idempotencyKey":"cancel-force"}),
    );
    assert_eq!(early["data"]["moveReason"], "lease_running");
    assert_eq!(early["data"]["side"], "source");

    let brought_back = client.call(
        "move.cancel",
        json!({"moveId":"move-commit","targetCancelled":true,"idempotencyKey":"cancel-target"}),
    );
    assert_eq!(brought_back["state"], "released");
    assert_harness_ready(&mut client, "after the session is brought back");
    updated(&mut client, "move-commit", "released");
    client.wait_state(&pane, "idle");
    // A move that was released is over: nothing commits it.
    let again = call_error(
        &mut client,
        "move.commit",
        json!({"moveId":"move-commit","idempotencyKey":"commit-2"}),
    );
    assert_eq!(again["data"]["kind"], "not_found");
}

#[test]
fn a_folder_that_changed_after_the_capture_goes_back_to_prepared() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-changed");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "changed");
    prepare(&mut client, &pane, "move-changed");
    updated(&mut client, "move-changed", "prepared");
    fs::write(work.join("new.txt"), "changed since\n").unwrap();
    client.call(
        "move.commit",
        json!({"moveId":"move-changed","idempotencyKey":"commit-changed"}),
    );
    let back = client.wait_for_notification("move.updated", |params| {
        params["moveId"] == "move-changed" && params["reason"] == "changed_since_prepare"
    });
    assert_eq!(back["state"], "prepared");
    assert_eq!(client.pane(&pane)["move"]["state"], "prepared");
    client.call(
        "move.cancel",
        json!({"moveId":"move-changed","idempotencyKey":"cancel-changed"}),
    );
    client.wait_state(&pane, "idle");
    assert_eq!(
        fs::read_to_string(work.join("new.txt")).unwrap(),
        "changed since\n"
    );
}

#[test]
fn a_running_turn_is_refused_unless_the_person_stops_it_and_a_move_id_is_bound_to_its_pane() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-turn");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "turn");
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"silent-no-output","idempotencyKey":"hold"}),
    );
    client.wait_state(&pane, "working");
    let refused = call_error(
        &mut client,
        "move.prepare",
        json!({"paneId":pane,"moveId":"move-turn","peer":{"engineId":"e","name":"Studio"},
        "idempotencyKey":"prepare-refused"}),
    );
    assert_eq!(refused["data"]["kind"], "move_refused");
    assert_eq!(refused["data"]["moveReason"], "turn_running");
    assert_eq!(client.pane(&pane)["state"], "working");

    let stopping = client.call(
        "move.prepare",
        json!({"paneId":pane,"moveId":"move-turn","peer":{"engineId":"e","name":"Studio"},
        "stopTurn":true,"idempotencyKey":"prepare-stopping"}),
    );
    assert_eq!(stopping["state"], "preparing");
    updated(&mut client, "move-turn", "prepared");
    assert_eq!(client.pane(&pane)["state"], "dead");
    assert_harness_ready(&mut client, "after the turn was stopped for the move");

    // The same key is the same answer; the same move id for another pane is a conflict.
    let (_, other) = agent_over(&rig, &mut client, &work, "turn-other");
    let conflict = call_error(
        &mut client,
        "move.prepare",
        json!({"paneId":other,"moveId":"move-turn","peer":{"engineId":"e","name":"Studio"},
        "idempotencyKey":"prepare-conflict"}),
    );
    assert_eq!(conflict["data"]["kind"], "idempotency_conflict");
}

#[test]
fn a_folder_git_cannot_carry_releases_the_pane_with_the_reason_and_the_agent_resumes() {
    let rig = Rig::new();
    let (_, work) = clone_of_origin(&rig.path.join("move-source-refused"));
    git(&work, &["remote", "remove", "origin"]);
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "refused");
    prepare(&mut client, &pane, "move-refused");
    let released = updated(&mut client, "move-refused", "released");
    assert_eq!(released["reason"], "no_origin");
    assert_harness_ready(&mut client, "after a move the folder refused");
    let view = client.wait_state(&pane, "idle");
    assert!(view.get("move").is_none_or(Value::is_null), "{view}");
    assert!(client.section("moves").is_empty());
}

#[test]
fn at_most_two_moves_are_open_at_once() {
    let rig = Rig::new();
    let mut client = rig.subscribed_client();
    let mut panes = Vec::new();
    for index in 0..3 {
        let (_, work) = clone_of_origin(&rig.path.join(format!("move-source-many-{index}")));
        let (_, pane) = agent_over(&rig, &mut client, &work, &format!("many-{index}"));
        panes.push(pane);
    }
    for (index, pane) in panes.iter().take(2).enumerate() {
        prepare(&mut client, pane, &format!("move-many-{index}"));
        updated(&mut client, &format!("move-many-{index}"), "prepared");
    }
    let third = call_error(
        &mut client,
        "move.prepare",
        json!({"paneId":panes[2],"moveId":"move-many-2","peer":{"engineId":"e","name":"Studio"},
        "idempotencyKey":"prepare-many-2"}),
    );
    assert_eq!(third["data"]["moveReason"], "too_many_moves");
    assert_ne!(client.pane(&panes[2])["state"], "dead");
}

#[test]
fn the_target_check_names_the_branch_the_session_arrives_on_and_a_move_back() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-back");
    let mut client = rig.subscribed_client();
    let (workspace, pane) = agent_over(&rig, &mut client, &work, "back");
    decide_folder(&rig, &workspace, "trusted");
    prepare(&mut client, &pane, "move-back-one");
    let prepared = updated(&mut client, "move-back-one", "prepared");
    let key = prepared["manifest"]["repoKey"].clone();
    let head = prepared["manifest"]["head"].clone();
    let check = |client: &mut Client, extra: Value| {
        let mut params = json!({"repoKey":key,"origin":"o","harness":"test-agent",
            "estimatedBytes":"1000"});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        client.call("move.target.check", params)
    };
    // The branch is checked out here, so a session of it arrives on a branch of its own.
    let asked = json!({"branch":"main","head":head,"moveId":"0123456789abcdef",
        "sourceEngineId":"engine-b"});
    let before = check(&mut client, asked.clone());
    assert_eq!(
        before["workspaces"][0]["arrivesOn"],
        "soyeht/move/main/01234567"
    );
    // Nothing was sent to that engine yet; with no branch the check says nothing of either.
    assert_eq!(before["moveBack"], false);
    let plain = check(&mut client, json!({}));
    assert!(plain.get("moveBack").is_none());
    assert!(plain["workspaces"][0].get("arrivesOn").is_none());
    // A new branch arrives on its own name.
    let fresh = check(&mut client, json!({"branch":"feat/new"}));
    assert_eq!(fresh["workspaces"][0]["arrivesOn"], "feat/new");

    client.call(
        "move.commit",
        json!({"moveId":"move-back-one","idempotencyKey":"commit-back"}),
    );
    let committed = updated(&mut client, "move-back-one", "committed");
    let after = check(&mut client, asked);
    assert_eq!(after["moveBack"], true);
    // The pane says when it moved, so a client that was not there can say it.
    let moved = client.pane(&pane)["move"]["at"].clone();
    assert!(moved.as_str().unwrap().ends_with('Z'), "{moved}");
    let other = check(
        &mut client,
        json!({"branch":"main","sourceEngineId":"engine-c"}),
    );
    assert_eq!(other["moveBack"], false);
    drop(committed);
}

#[test]
fn the_target_check_refuses_a_branch_a_head_or_an_id_git_should_not_be_asked_about() {
    let rig = Rig::new();
    let work = dirty_clone(&rig, "move-source-plain");
    let mut client = rig.subscribed_client();
    let (_, _pane) = agent_over(&rig, &mut client, &work, "plain");
    for extra in [
        json!({"branch":"bad\nname"}),
        json!({"branch":"main","head":"not-an-id"}),
        json!({"branch":"main","moveId":"Upper"}),
    ] {
        let mut params = json!({"repoKey":"k","origin":"o","harness":"test-agent",
            "estimatedBytes":"1"});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let error = call_error(&mut client, "move.target.check", params);
        assert_eq!(error["data"]["kind"], "invalid_params", "{extra}");
    }
}
