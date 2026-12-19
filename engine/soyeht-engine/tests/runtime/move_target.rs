//! The target's side of a move over the wire, first half (contract 26, sections 7.1, 8.2 and
//! 9.2): `move.target.check`, `move.receive`, `move.part.put`, `move.cancel` and the expiry of a
//! move nobody carries on, with the hostile manifests and parts a stranger could send. The
//! folders are real git repositories; the agent is the scripted one.

use super::language_and_project_search::decide_folder;
use super::move_check::{agent_over, clone_of_origin, reasons};
use super::*;
use soyeht_protocol::{AttachmentRef, attachment::attachment_frames};

const PART: usize = 1 << 20;

/// An engine that has the project open, trusted, with a harness that has run.
struct Target {
    rig: Rig,
    client: Client,
    workspace: String,
    key: String,
    origin: String,
}

fn target(name: &str) -> Target {
    let rig = Rig::new();
    let (origin, work) = clone_of_origin(&rig.path.join(name));
    let mut client = rig.subscribed_client();
    let (workspace, _) = agent_over(&rig, &mut client, &work, name);
    decide_folder(&rig, &workspace, "trusted");
    let origin_path = soyeht_platform::fs::canonicalize(&origin).unwrap();
    Target {
        rig,
        client,
        workspace,
        key: format!("file:{}", origin_path.display()),
        origin: origin.display().to_string(),
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The bytes of an artifact of `size` bytes whose content depends on `seed`.
fn content(seed: u8, size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| seed.wrapping_add((index % 251) as u8))
        .collect()
}

fn artifact(kind: &str, bytes: &[u8]) -> Value {
    let hashes: Vec<String> = bytes.chunks(PART).map(hash).collect();
    json!({"kind":kind,"bytes":bytes.len().to_string(),"sha256":hash(bytes),
        "parts":hashes.len(),"partHashes":hashes})
}

/// A manifest of the project of `target`, carrying a git artifact of two parts and a transcript.
struct Move {
    id: String,
    git: Vec<u8>,
    transcript: Vec<u8>,
    manifest: Value,
}

fn a_move(target: &Target, id: &str) -> Move {
    let git = content(7, PART + 10);
    let transcript = content(9, 100);
    let manifest = json!({
        "moveId": id, "repoKey": target.key, "origin": target.origin,
        "branch": "feature", "head": "a".repeat(40),
        "artifacts": [artifact("git", &git), artifact("transcript", &transcript)],
        "pane": {"name":"Pane","harness":"test-agent"},
        "leftBehind": {"ignored":0,"large":{"names":[],"count":0},"secret":{"names":[],"count":0}},
        "sourceName": "Studio", "at": "2026-12-17T00:00:00Z",
    });
    Move {
        id: id.into(),
        git,
        transcript,
        manifest,
    }
}

fn receive_params(target: &Target, one: &Move, key: &str) -> Value {
    json!({"moveId":one.id,"manifest":one.manifest,
        "peer":{"engineId":"engine-a","name":"Studio"},
        "workspaceId":target.workspace,"idempotencyKey":key})
}

fn receive(target: &mut Target, one: &Move) -> Value {
    let params = receive_params(target, one, &format!("receive-{}", one.id));
    target.client.call("move.receive", params)
}

fn receive_error(target: &mut Target, params: Value) -> Value {
    let response = target.client.request("move.receive", params);
    assert!(response.get("error").is_some(), "answered {response}");
    response["error"].clone()
}

pub(super) fn put_params(id: &str, kind: &str, index: usize, bytes: &[u8], key: &str) -> Value {
    json!({"moveId":id,"artifact":kind,"index":index,"sha256":hash(bytes),
        "data":{"attachmentId":Uuid::new_v4().to_string(),"mimeType":"application/octet-stream",
            "name":"part","bytes":bytes.len().to_string()},
        "idempotencyKey":key})
}

/// Sends a part: its bytes as frames, then the request that names them.
pub(super) fn send_part(client: &mut Client, params: &Value, bytes: &[u8]) -> Value {
    let reference: AttachmentRef = serde_json::from_value(params["data"].clone()).unwrap();
    for frame in attachment_frames(&reference, bytes).unwrap() {
        frame.write_to(&mut client.socket).unwrap();
    }
    client.request("move.part.put", params.clone())
}

fn put(target: &mut Target, id: &str, kind: &str, index: usize, bytes: &[u8]) -> Value {
    let key = format!("put-{id}-{kind}-{index}-{}", hash(bytes));
    let response = send_part(
        &mut target.client,
        &put_params(id, kind, index, bytes, &key),
        bytes,
    );
    assert!(response.get("error").is_none(), "answered {response}");
    response["result"].clone()
}

fn put_all(target: &mut Target, one: &Move) -> Value {
    let mut last = Value::Null;
    for (kind, bytes) in [("git", &one.git), ("transcript", &one.transcript)] {
        for (index, part) in bytes.chunks(PART).enumerate() {
            last = put(target, &one.id, kind, index, part);
        }
    }
    last
}

fn error_of(response: &Value) -> &Value {
    assert!(response.get("error").is_some(), "answered {response}");
    &response["error"]
}

fn staged(target: &Target, id: &str) -> Vec<String> {
    names_in(&target.rig.path.join("moves").join(id))
}

/// The names in a folder, sorted; none when it is not there.
pub(crate) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn state_of(target: &mut Target, id: &str) -> Value {
    target.client.call("move.status", json!({"moveId":id}))["moves"][0].clone()
}

fn updated(target: &mut Target, id: &str, state: &'static str) -> Value {
    target
        .client
        .wait_for_notification("move.updated", |params| {
            params["moveId"] == id && params["state"] == state
        })
}

fn check(target: &mut Target, key: &str, harness: &str, estimated: &str) -> Value {
    target.client.call(
        "move.target.check",
        json!({"repoKey":key,"origin":"o","harness":harness,"estimatedBytes":estimated}),
    )
}

#[test]
fn the_check_lists_the_workspaces_of_the_project_and_says_what_would_refuse() {
    let mut target = target("check-lists");
    let key = target.key.clone();
    let answer = check(&mut target, &key, "test-agent", "1000");
    assert_eq!(answer["ready"], true, "{answer}");
    assert_eq!(answer["refusals"], json!([]));
    assert_eq!(answer["workspaces"][0]["workspaceId"], target.workspace);
    assert_eq!(answer["workspaces"][0]["trust"], "trusted");
    assert_eq!(answer["workspaces"][0]["harness"], "ready");
    assert_eq!(answer["workspaces"][0]["origin"], target.origin);
    assert_eq!(answer["otherOrigins"], json!([]));

    // Another key: the project is open here, but over another origin, which is listed apart.
    let other = check(&mut target, "host/other/project", "test-agent", "1000");
    assert_eq!(reasons(&other), ["repository_not_found"]);
    assert_eq!(other["ready"], false);
    assert_eq!(other["workspaces"], json!([]));
    assert_eq!(other["otherOrigins"][0]["workspaceId"], target.workspace);
    assert_eq!(other["otherOrigins"][0]["origin"], target.origin);

    let missing = check(&mut target, &key, "no-such-harness", "1000");
    assert_eq!(reasons(&missing), ["harness_not_installed"]);
    // More than the disk can hold twice over.
    let huge = check(&mut target, &key, "test-agent", "18446744073709551615");
    assert_eq!(reasons(&huge), ["no_space"]);
    let malformed = target.client.request(
        "move.target.check",
        json!({"repoKey":key,"origin":"o","harness":"test-agent","estimatedBytes":"-1"}),
    );
    assert_eq!(error_of(&malformed)["data"]["kind"], "invalid_params");

    decide_folder(&target.rig, &target.workspace, "restricted");
    let restricted = check(&mut target, &key, "test-agent", "1000");
    assert_eq!(reasons(&restricted), ["folder_not_trusted"]);
    assert_eq!(restricted["workspaces"][0]["trust"], "restricted");
}

#[test]
fn receive_binds_the_move_to_its_manifest_and_the_parts_make_it_received() {
    let mut target = target("receive-parts");
    let one = a_move(&target, "move-receive");
    let received = receive(&mut target, &one);
    assert_eq!(received["state"], "receiving");
    assert_eq!(
        received["missing"],
        json!([{"artifact":"git","indexes":[0,1]},{"artifact":"transcript","indexes":[0]}])
    );
    let event = updated(&mut target, "move-receive", "receiving");
    assert_eq!(event["side"], "target");
    assert_eq!(event["peer"]["name"], "Studio");
    assert_eq!(event["workspaceId"], target.workspace);

    // The same request again is the first answer; the same manifest under a new key reads what
    // is held; another manifest is a conflict.
    let again = receive(&mut target, &one);
    assert_eq!(again, received);
    let params = receive_params(&target, &one, "receive-again");
    assert_eq!(
        target.client.call("move.receive", params)["missing"],
        received["missing"]
    );
    let mut other = a_move(&target, "move-receive");
    other.manifest["branch"] = json!("another");
    let params = receive_params(&target, &other, "receive-other");
    let conflict = receive_error(&mut target, params);
    assert_eq!(
        conflict["data"]["kind"], "idempotency_conflict",
        "{conflict}"
    );

    let first = put(&mut target, "move-receive", "git", 1, &one.git[PART..]);
    assert_eq!(first["received"], 1);
    assert_eq!(first["missing"][0], json!({"artifact":"git","indexes":[0]}));
    assert_eq!(state_of(&mut target, "move-receive")["state"], "receiving");
    // The same part again changes nothing.
    assert_eq!(
        put(&mut target, "move-receive", "git", 1, &one.git[PART..]),
        first
    );
    // A carrier that comes back reads what is held.
    let params = receive_params(&target, &one, "receive-resume");
    let resumed = target.client.call("move.receive", params);
    assert_eq!(resumed["state"], "receiving");
    assert_eq!(
        resumed["missing"][0],
        json!({"artifact":"git","indexes":[0]})
    );

    let done = put_all(&mut target, &one);
    assert_eq!(done, json!({"received":3,"missing":[]}));
    updated(&mut target, "move-receive", "received");
    assert_eq!(state_of(&mut target, "move-receive")["state"], "received");
    assert_eq!(
        staged(&target, "move-receive"),
        ["git.0.part", "git.1.part", "transcript.0.part"]
    );
    let params = receive_params(&target, &one, "receive-after");
    let after = target.client.call("move.receive", params);
    assert_eq!(after, json!({"state":"received","missing":[]}));
    assert_eq!(target.client.section("moves").len(), 1);
}

fn hostile(mut change: impl FnMut(&mut Value)) -> Value {
    let mut target = target("hostile-shape");
    let mut one = a_move(&target, "move-hostile");
    change(&mut one.manifest);
    let params = receive_params(&target, &one, "receive-hostile");
    let error = receive_error(&mut target, params);
    // Nothing was kept.
    assert_eq!(
        target.client.call("move.status", json!({}))["moves"],
        json!([])
    );
    assert_eq!(staged(&target, "move-hostile"), Vec::<String>::new());
    error
}

fn invalid(error: &Value) {
    assert_eq!(error["data"]["kind"], "invalid_params", "{error}");
}

fn refused(error: &Value, reason: &str) {
    assert_eq!(error["data"]["kind"], "move_refused", "{error}");
    assert_eq!(error["data"]["moveReason"], reason);
    assert_eq!(error["data"]["side"], "target");
}

#[test]
fn a_manifest_a_stranger_wrote_is_refused_before_anything_is_held() {
    invalid(&hostile(|manifest| {
        manifest["moveId"] = json!("another-move")
    }));
    invalid(&hostile(|manifest| {
        manifest["head"] = json!("not-a-commit")
    }));
    invalid(&hostile(|manifest| {
        manifest["head"] = json!("A".repeat(40))
    }));
    invalid(&hostile(|manifest| {
        manifest["branch"] = json!("two\nlines")
    }));
    invalid(&hostile(|manifest| manifest["branch"] = json!("")));
    invalid(&hostile(|manifest| {
        manifest["repoKey"] = json!("k".repeat(5000))
    }));
    invalid(&hostile(|manifest| manifest["origin"] = json!("o\u{0}")));
    refused(
        &hostile(|manifest| manifest["subfolder"] = json!("../outside")),
        "unsafe_path",
    );
    refused(
        &hostile(|manifest| manifest["subfolder"] = json!("/etc")),
        "unsafe_path",
    );
    refused(
        &hostile(|manifest| manifest["subfolder"] = json!("a\\b")),
        "unsafe_path",
    );
    let names: Vec<String> = (0..201).map(|number| format!("file-{number}")).collect();
    invalid(&hostile(|manifest| {
        manifest["leftBehind"]["large"] = json!({"names":names,"count":201});
    }));
    invalid(&hostile(|manifest| {
        manifest["leftBehind"]["secret"]["names"] = json!(["x".repeat(257)]);
    }));
}

#[test]
fn the_sizes_counts_and_hashes_of_the_artifacts_are_read_against_the_limits() {
    let git = |manifest: &mut Value, field: &str, value: Value| {
        manifest["artifacts"][0][field] = value;
    };
    invalid(&hostile(|manifest| git(manifest, "bytes", json!("010"))));
    invalid(&hostile(|manifest| git(manifest, "bytes", json!("-5"))));
    invalid(&hostile(|manifest| {
        git(manifest, "bytes", json!("99999999999999999999999"))
    }));
    invalid(&hostile(|manifest| git(manifest, "bytes", json!("0"))));
    // The parts do not describe the bytes: one too few, one too many, a hash that is not one.
    invalid(&hostile(|manifest| git(manifest, "parts", json!(1))));
    invalid(&hostile(|manifest| git(manifest, "parts", json!(3))));
    invalid(&hostile(|manifest| {
        manifest["artifacts"][0]["partHashes"]
            .as_array_mut()
            .unwrap()
            .pop();
    }));
    invalid(&hostile(|manifest| git(manifest, "sha256", json!("zz"))));
    invalid(&hostile(|manifest| {
        manifest["artifacts"][0]["partHashes"][0] = json!("A".repeat(64));
    }));
    invalid(&hostile(|manifest| {
        git(manifest, "kind", json!("transcript"))
    }));
    invalid(&hostile(|manifest| {
        git(manifest, "kind", json!("surprise"))
    }));
    invalid(&hostile(|manifest| {
        manifest["artifacts"].as_array_mut().unwrap().remove(1);
    }));
    // Over a limit: the git artifact over `moveGitBytes`, a transcript over its own, too many
    // parts, and all of them together over `moveBytes`.
    let too_many = |size: usize| {
        let parts = size.div_ceil(PART);
        json!({"bytes":size.to_string(),"parts":parts,"partHashes":vec![hash(b"x"); parts]})
    };
    for (index, size) in [(0, 65 * PART), (1, 9 * PART)] {
        let described = too_many(size);
        refused(
            &hostile(|manifest| {
                for field in ["bytes", "parts", "partHashes"] {
                    manifest["artifacts"][index][field] = described[field].clone();
                }
            }),
            "too_large",
        );
    }
    refused(
        &hostile(|manifest| {
            let described = too_many(97 * PART);
            for field in ["bytes", "parts", "partHashes"] {
                manifest["artifacts"][0][field] = described[field].clone();
            }
            let mut native = manifest["artifacts"][1].clone();
            native["kind"] = json!("native");
            manifest["artifacts"].as_array_mut().unwrap().push(native);
        }),
        "too_large",
    );
}

#[test]
fn receive_refuses_a_project_a_harness_or_a_folder_this_machine_cannot_take() {
    let mut target = target("receive-refusals");
    let one = a_move(&target, "move-restricted");

    let mut elsewhere = a_move(&target, "move-refusals");
    elsewhere.manifest["repoKey"] = json!("host/other/project");
    let params = receive_params(&target, &elsewhere, "receive-elsewhere");
    refused(&receive_error(&mut target, params), "repository_not_found");
    // The person said it is the same project: git proves it later.
    let mut params = receive_params(&target, &elsewhere, "receive-confirmed");
    params["confirmSameRepository"] = json!(true);
    assert_eq!(
        target.client.call("move.receive", params)["state"],
        "receiving"
    );
    target.client.call(
        "move.cancel",
        json!({"moveId":"move-refusals","idempotencyKey":"cancel-confirmed"}),
    );

    let ghost = a_move(&target, "move-ghost-workspace");
    let mut params = receive_params(&target, &ghost, "receive-ghost");
    params["workspaceId"] = json!("no-such-workspace");
    assert_eq!(
        receive_error(&mut target, params)["data"]["kind"],
        "not_found"
    );

    let mut no_harness = a_move(&target, "move-no-harness");
    no_harness.manifest["pane"]["harness"] = json!("no-such-harness");
    let params = receive_params(&target, &no_harness, "receive-no-harness");
    refused(&receive_error(&mut target, params), "harness_not_installed");

    decide_folder(&target.rig, &target.workspace, "restricted");
    let params = receive_params(&target, &one, "receive-restricted");
    refused(&receive_error(&mut target, params), "folder_not_trusted");
    // The person trusts the folder again (another request, so another key).
    target.rig.client().call(
        "project.trust.set",
        json!({"workspaceId":target.workspace,"trust":"trusted","idempotencyKey":"trust-again"}),
    );
    assert_eq!(receive(&mut target, &one)["state"], "receiving");
}

#[test]
fn at_most_the_active_moves_are_open_at_once_and_a_cancelled_one_frees_its_place() {
    let mut target = target("receive-busy");
    for number in 0..2 {
        let one = a_move(&target, &format!("move-busy-{number}"));
        assert_eq!(receive(&mut target, &one)["state"], "receiving");
    }
    let third = a_move(&target, "move-busy-2");
    let params = receive_params(&target, &third, "receive-third");
    refused(&receive_error(&mut target, params), "too_many_moves");
    let busy = check(&mut target, "x", "test-agent", "1");
    assert!(reasons(&busy).contains(&"too_many_moves".to_owned()));

    target.client.call(
        "move.cancel",
        json!({"moveId":"move-busy-0","idempotencyKey":"cancel-busy-0"}),
    );
    assert_eq!(receive(&mut target, &third)["state"], "receiving");
}

fn put_error(target: &mut Target, params: Value, bytes: &[u8]) -> Value {
    let response = send_part(&mut target.client, &params, bytes);
    error_of(&response).clone()
}

#[test]
fn a_part_is_held_only_when_it_is_the_one_the_manifest_names() {
    let mut target = target("put-hostile");
    let one = a_move(&target, "move-put");
    receive(&mut target, &one);
    let id = "move-put";
    let first = &one.git[..PART];

    // Another part's bytes at this place, a hash that is not the manifest's, a size that is not
    // the one the manifest fixes, a part past the end, an artifact the move does not carry.
    let other = &one.git[PART..];
    invalid(&put_error(
        &mut target,
        put_params(id, "git", 0, other, "put-other"),
        other,
    ));
    let mut lying = put_params(id, "git", 0, first, "put-lying");
    lying["sha256"] = json!(hash(other));
    invalid(&put_error(&mut target, lying, first));
    let mut wrong = put_params(id, "git", 0, first, "put-wrong-bytes");
    wrong["data"]["bytes"] = json!(first.len().to_string());
    let mut tampered = first.to_vec();
    tampered[0] ^= 1;
    invalid(&put_error(&mut target, wrong, &tampered));
    let short = &first[..PART - 1];
    invalid(&put_error(
        &mut target,
        put_params(id, "git", 0, short, "put-short"),
        short,
    ));
    invalid(&put_error(
        &mut target,
        put_params(id, "git", 2, first, "put-past"),
        first,
    ));
    invalid(&put_error(
        &mut target,
        put_params(id, "native", 0, first, "put-native"),
        first,
    ));
    let big = content(1, PART + 1);
    let error = put_error(&mut target, put_params(id, "git", 0, &big, "put-big"), &big);
    assert_eq!(
        error["data"]["kind"], "attachment_limit_exceeded",
        "{error}"
    );

    // A move this engine does not hold, or holds as a source.
    let ghost = put_params("move-ghost", "git", 0, first, "put-ghost");
    assert_eq!(
        put_error(&mut target, ghost, first)["data"]["kind"],
        "not_found"
    );
    // Nothing of it was kept.
    assert_eq!(staged(&target, id), Vec::<String>::new());
    assert_eq!(state_of(&mut target, id)["state"], "receiving");

    // The same key with other bytes is not the same request.
    let key = "put-same-key";
    assert_eq!(put(&mut target, id, "git", 0, first)["received"], 1);
    let first_call = put_params(id, "git", 1, other, key);
    let response = send_part(&mut target.client, &first_call, other);
    assert!(response.get("error").is_none(), "{response}");
    let again = put_params(id, "transcript", 0, &one.transcript, key);
    let conflict = put_error(&mut target, again, &one.transcript);
    assert_eq!(
        conflict["data"]["kind"], "idempotency_conflict",
        "{conflict}"
    );
}

#[test]
fn an_artifact_whose_whole_hash_is_wrong_is_dropped_and_listed_again() {
    let mut target = target("put-whole");
    let mut one = a_move(&target, "move-whole");
    // The manifest's hash of the whole git artifact is not the hash of its parts.
    one.manifest["artifacts"][0]["sha256"] = json!(hash(b"not the bundle"));
    receive(&mut target, &one);
    put(&mut target, "move-whole", "transcript", 0, &one.transcript);
    put(&mut target, "move-whole", "git", 0, &one.git[..PART]);
    let last = put(&mut target, "move-whole", "git", 1, &one.git[PART..]);
    assert_eq!(last["received"], 1);
    assert_eq!(last["missing"], json!([{"artifact":"git","indexes":[0,1]}]));
    assert_eq!(staged(&target, "move-whole"), ["transcript.0.part"]);
    assert_eq!(state_of(&mut target, "move-whole")["state"], "receiving");
}

#[test]
fn a_target_move_is_cancelled_by_the_carrier_and_a_cancelled_one_takes_nothing_more() {
    let mut target = target("cancel");
    let one = a_move(&target, "move-cancel");
    receive(&mut target, &one);
    put(&mut target, "move-cancel", "transcript", 0, &one.transcript);
    assert_eq!(staged(&target, "move-cancel").len(), 1);

    let cancel = json!({"moveId":"move-cancel","idempotencyKey":"cancel-1"});
    assert_eq!(
        target.client.call("move.cancel", cancel.clone()),
        json!({"state":"cancelled"})
    );
    let event = updated(&mut target, "move-cancel", "cancelled");
    assert_eq!(event["reason"], "cancelled");
    assert_eq!(
        target.client.call("move.cancel", cancel),
        json!({"state":"cancelled"})
    );
    // Asked again with a new key, it still says what it is.
    let again = json!({"moveId":"move-cancel","idempotencyKey":"cancel-2"});
    assert_eq!(
        target.client.call("move.cancel", again),
        json!({"state":"cancelled"})
    );
    let gone = || {
        let folder = target.rig.path.join("moves").join("move-cancel");
        (!folder.exists())
            .then_some(())
            .ok_or_else(|| "staged".to_owned())
    };
    eventually("the staging is removed", gone);
    assert_eq!(state_of(&mut target, "move-cancel")["state"], "cancelled");
    assert_eq!(target.client.section("moves"), Vec::<Value>::new());

    let late = put_params("move-cancel", "git", 0, &one.git[..PART], "put-late");
    assert_eq!(
        put_error(&mut target, late, &one.git[..PART])["data"]["kind"],
        "not_found"
    );
    assert!(!target.rig.path.join("moves").join("move-cancel").exists());
    // The id is bound for good: it cannot be received again with another manifest.
    let mut other = a_move(&target, "move-cancel");
    other.manifest["branch"] = json!("another");
    let params = receive_params(&target, &other, "receive-after-cancel");
    assert_eq!(
        receive_error(&mut target, params)["data"]["kind"],
        "idempotency_conflict"
    );
    let unknown = target.client.request(
        "move.cancel",
        json!({"moveId":"move-nothing","idempotencyKey":"cancel-unknown"}),
    );
    assert_eq!(error_of(&unknown)["data"]["kind"], "not_found");
}

#[test]
fn a_move_nobody_carries_on_expires_and_the_target_holds_nothing_of_it() {
    let rig_marker = |target: &Target, name: &str, seconds: &str| {
        fs::write(target.rig.path.join(name), seconds).unwrap();
    };
    let mut target = target("expire");
    rig_marker(&target, "test-move-idle-sec", "2");
    let one = a_move(&target, "move-expire");
    receive(&mut target, &one);
    put(&mut target, "move-expire", "transcript", 0, &one.transcript);
    let event = updated(&mut target, "move-expire", "cancelled");
    assert_eq!(event["reason"], "expired");
    eventually("the staging is removed", || {
        (!target.rig.path.join("moves").join("move-expire").exists())
            .then_some(())
            .ok_or_else(|| "staged".to_owned())
    });
    assert_eq!(state_of(&mut target, "move-expire")["reason"], "expired");
}

#[test]
fn what_a_target_holds_survives_a_restart_of_the_engine() {
    let mut target = target("restart");
    let one = a_move(&target, "move-restart");
    receive(&mut target, &one);
    put(&mut target, "move-restart", "git", 1, &one.git[PART..]);
    target.rig.kill_engine();
    target.rig.start();
    target.client = target.rig.subscribed_client();
    let status = state_of(&mut target, "move-restart");
    assert_eq!(status["state"], "receiving");
    assert_eq!(status["side"], "target");
    let params = receive_params(&target, &one, "receive-restart");
    let resumed = target.client.call("move.receive", params);
    assert_eq!(
        resumed["missing"],
        json!([{"artifact":"git","indexes":[0]},{"artifact":"transcript","indexes":[0]}])
    );
    put(&mut target, "move-restart", "git", 0, &one.git[..PART]);
    put(
        &mut target,
        "move-restart",
        "transcript",
        0,
        &one.transcript,
    );
    assert_eq!(state_of(&mut target, "move-restart")["state"], "received");
}

#[test]
fn a_restart_sweeps_the_folder_of_a_move_that_has_ended_and_keeps_an_open_one() {
    let mut target = target("sweep");
    let one = a_move(&target, "move-sweep-open");
    receive(&mut target, &one);
    put(
        &mut target,
        "move-sweep-open",
        "transcript",
        0,
        &one.transcript,
    );
    // What a stop between the end of a move and the removal of its folder leaves behind.
    let stale = target.rig.path.join("moves").join("move-sweep-gone");
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join("git.bundle"), b"left").unwrap();
    target.rig.kill_engine();
    target.rig.start();
    target.client = target.rig.subscribed_client();
    eventually("the stale folder is swept", || {
        (!stale.exists())
            .then_some(())
            .ok_or_else(|| "kept".to_owned())
    });
    assert!(
        target
            .rig
            .path
            .join("moves")
            .join("move-sweep-open")
            .join("transcript.0.part")
            .exists()
    );
}

#[test]
fn a_target_move_is_not_released_by_force_and_an_id_is_lower_case() {
    let mut target = target("force");
    let one = a_move(&target, "move-force");
    receive(&mut target, &one);
    let forced = target.client.request(
        "move.cancel",
        json!({"moveId":"move-force","force":true,"idempotencyKey":"cancel-force"}),
    );
    assert_eq!(error_of(&forced)["data"]["kind"], "invalid_params");
    let upper = a_move(&target, "Move-Upper");
    let params = receive_params(&target, &upper, "receive-upper");
    assert_eq!(
        receive_error(&mut target, params)["data"]["kind"],
        "invalid_params"
    );
}
