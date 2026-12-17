//! The target's side of a move over the wire, second half (contract 26, sections 5.2, 6 and 8.1):
//! `move.materialize`, the arrival pane that nothing runs in, `move.start` after the source
//! committed, and `move.cancel` of an arrival. Two real engines over real git repositories; the
//! carrier's part is played by the test.

use super::language_and_project_search::decide_folder;
use super::move_check::{agent_over, git};
use super::move_source::{dirty_clone, part_bytes, prepare, updated};
use super::move_target::{put_params, send_part};
use super::*;

/// A source with unpushed and uncommitted work and a conversation, and a target that has a clone
/// of the same origin open and trusted.
struct Pair {
    /// Kept so its engine runs as long as the test does.
    _source: Rig,
    from: Client,
    pane: String,
    work: PathBuf,
    target: Rig,
    to: Client,
    app: Client,
    workspace: String,
    clone: PathBuf,
}

fn pair(name: &str) -> Pair {
    let source = Rig::new();
    let work = dirty_clone(&source, name);
    fs::write(work.join("local.txt"), "local\n").unwrap();
    git(&work, &["add", "local.txt"]);
    git(&work, &["commit", "-m", "local"]);
    let mut from = source.subscribed_client();
    let (_, pane) = agent_over(&source, &mut from, &work, name);
    from.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","idempotencyKey":format!("hello-{name}")}),
    );
    wait_until("the conversation", || {
        transcript_items(&mut from, &pane).len() >= 2
    });
    let target = source.alongside();
    let clone = target.path.join(format!("{name}-target"));
    let origin = source.path.join(name).join("origin.git");
    git(
        &target.path,
        &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
    );
    let mut to = target.subscribed_client();
    let (workspace, _) = agent_over(&target, &mut to, &clone, &format!("{name}-t"));
    decide_folder(&target, &workspace, "trusted");
    let app = target.client();
    Pair {
        _source: source,
        from,
        pane,
        work,
        target,
        to,
        app,
        workspace,
        clone,
    }
}

impl Pair {
    /// The source prepares, and the target receives every part.
    fn carry(&mut self, id: &str) -> Value {
        self.carry_with(id, None)
    }

    /// The same, with `transcript` in place of the conversation the source packed: what a stranger
    /// who made its own manifest would send.
    fn carry_with(&mut self, id: &str, transcript: Option<&[u8]>) -> Value {
        prepare(&mut self.from, &self.pane, id);
        let mut manifest = updated(&mut self.from, id, "prepared")["manifest"].clone();
        if let Some(bytes) = transcript {
            let hash = format!("{:x}", Sha256::digest(bytes));
            for artifact in manifest["artifacts"].as_array_mut().unwrap() {
                if artifact["kind"] == "transcript" {
                    *artifact = json!({"kind":"transcript","bytes":bytes.len().to_string(),
                        "sha256":hash,"parts":1,"partHashes":[hash]});
                }
            }
        }
        let params = json!({"moveId":id,"manifest":manifest,
            "peer":{"engineId":"engine-a","name":"Studio"},
            "workspaceId":self.workspace,"idempotencyKey":format!("receive-{id}")});
        self.to.call("move.receive", params);
        for artifact in manifest["artifacts"].as_array().unwrap() {
            let kind = artifact["kind"].as_str().unwrap();
            for index in 0..artifact["parts"].as_u64().unwrap() {
                let (_, mut bytes) = part_bytes(&mut self.from, id, kind, index);
                if let (Some(stranger), "transcript") = (transcript, kind) {
                    bytes = stranger.to_vec();
                }
                let key = format!("put-{id}-{kind}-{index}");
                let params = put_params(id, kind, index as usize, &bytes, &key);
                let response = send_part(&mut self.to, &params, &bytes);
                assert!(response.get("error").is_none(), "answered {response}");
            }
        }
        updated(&mut self.to, id, "received");
        manifest
    }

    fn materialize(&mut self, id: &str, trust: bool) -> Value {
        self.app.call(
            "move.materialize",
            json!({"moveId":id,"trustWorktree":trust,"idempotencyKey":format!("materialize-{id}")}),
        );
        updated(&mut self.to, id, "arrived")
    }
}

#[test]
fn a_move_arrives_in_a_worktree_with_its_work_and_nothing_runs_until_the_start() {
    let mut pair = pair("arrival");
    let manifest = pair.carry("arrive-one");
    let arrived = pair.materialize("arrive-one", true);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    assert_eq!(arrived["workspaceId"], pair.workspace);
    // The branch is checked out in the target's own clone, so the arrival is on a move branch.
    let branch = arrived["branch"].as_str().unwrap();
    assert!(branch.starts_with("soyeht/move/main/"), "{branch}");
    let kinds: Vec<_> = arrived["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["kind"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, ["branch_in_use"]);

    let view = pair.to.pane(&pane);
    assert_eq!(view["move"]["state"], "arrived");
    assert_eq!(view["move"]["peer"]["name"], "Studio");
    let worktree = PathBuf::from(view["cwd"].as_str().unwrap());
    let base = soyeht_platform::fs::canonicalize(&pair.clone).unwrap();
    assert!(
        worktree.starts_with(base.join(".test-worktrees")),
        "{worktree:?}"
    );
    assert_eq!(git(&worktree, &["branch", "--show-current"]), branch);
    assert_eq!(
        fs::read_to_string(worktree.join("a.txt")).unwrap(),
        "one\ntwo\n"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("new.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("local.txt")).unwrap(),
        "local\n"
    );
    assert!(!worktree.join(".env").exists());
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), manifest["head"]);
    let status = git(&worktree, &["status", "--porcelain"]);
    assert!(
        status.contains("a.txt") && status.contains("new.txt"),
        "{status}"
    );
    // The person's own checkout is not touched.
    assert_eq!(git(&pair.clone, &["branch", "--show-current"]), "main");
    assert!(!pair.clone.join("new.txt").exists());

    // The conversation came with it, ahead of the marker, and no agent runs.
    let items = transcript_items(&mut pair.to, &pane);
    assert!(items.len() >= 3, "{items:?}");
    assert!(
        items.last().unwrap()["text"]
            .as_str()
            .unwrap()
            .starts_with("Moved here from Studio")
    );
    assert!(view["agent"]["sessionId"].is_null());
    // A prompt for an agent that is arriving is refused in its words.
    let refused = pair.to.request(
        "pane.prompt",
        json!({"paneId":pane,"text":"now","idempotencyKey":"too-early"}),
    );
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("arriving from Studio")
    );
    // Asking again for the step is the same step.
    let again = pair.app.call(
        "move.materialize",
        json!({"moveId":"arrive-one","idempotencyKey":"materialize-again"}),
    );
    assert_eq!(again["state"], "arrived");

    // Nothing starts before the source commits and the carrier says so.
    let early = pair.to.request(
        "move.start",
        json!({"moveId":"arrive-one","commitSeq":"0","continue":false,"idempotencyKey":"start-zero"}),
    );
    assert_eq!(early["error"]["data"]["kind"], "invalid_params");
    assert!(pair.to.pane(&pane)["agent"]["sessionId"].is_null());

    pair.from.call(
        "move.commit",
        json!({"moveId":"arrive-one","idempotencyKey":"commit-one"}),
    );
    let committed = updated(&mut pair.from, "arrive-one", "committed");
    let seq = committed["commitSeq"].as_str().unwrap().to_owned();
    let started = pair.to.call(
        "move.start",
        json!({"moveId":"arrive-one","commitSeq":seq,"continue":true,"idempotencyKey":"start-one"}),
    );
    assert_eq!(started["state"], "starting");
    let done = updated(&mut pair.to, "arrive-one", "started");
    assert_eq!(done["continuation"], "package");
    let view = pair.to.pane(&pane);
    assert!(view.get("move").is_none_or(Value::is_null));
    wait_until("the agent of the arrival", || {
        pair.to.pane(&pane)["agent"]["sessionId"].is_string()
    });
    // The package and the prompt of the person's choice ran; the target's row says it is started.
    let row = pair.to.call("move.status", json!({"moveId":"arrive-one"}));
    assert_eq!(row["moves"][0]["state"], "started");
    assert_eq!(row["moves"][0]["continuation"], "package");
    drop(pair.work);
}

#[test]
fn a_cancelled_arrival_takes_its_pane_and_worktree_away_and_a_changed_one_stays() {
    let mut pair = pair("cancel-arrival");
    pair.carry("arrive-two");
    let arrived = pair.materialize("arrive-two", false);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    let kinds: Vec<_> = arrived["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["kind"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        kinds.contains(&"worktree_untrusted".to_owned()),
        "{kinds:?}"
    );
    let worktree = PathBuf::from(pair.to.pane(&pane)["cwd"].as_str().unwrap());
    // The person worked in it: cancelling keeps the worktree and says so.
    fs::write(worktree.join("mine.txt"), "mine\n").unwrap();
    let cancelled = pair.to.call(
        "move.cancel",
        json!({"moveId":"arrive-two","idempotencyKey":"cancel-two"}),
    );
    assert_eq!(cancelled["state"], "cancelled");
    let kept = pair.to.wait_for_notification("move.updated", |params| {
        params["moveId"] == "arrive-two" && params["reason"] == "worktree_kept"
    });
    assert_eq!(kept["state"], "cancelled");
    assert!(worktree.join("mine.txt").exists());
    let closed = pair.to.notifications("pane.closed");
    assert!(closed.iter().any(|event| event["paneId"] == pane));
    // Once the person's file is gone, the move's worktree can be removed by name.
    fs::remove_file(worktree.join("mine.txt")).unwrap();
    git(&worktree, &["checkout", "--", "."]);
    git(&worktree, &["clean", "-fd"]);
    let cleaned = pair.to.call(
        "move.worktree.clean",
        json!({"moveId":"arrive-two","idempotencyKey":"clean-two"}),
    );
    assert_eq!(cleaned["cleaned"], true, "{cleaned}");
    assert!(!worktree.exists());
}

#[test]
fn a_folder_that_is_not_trusted_refuses_the_arrival_and_the_move_can_still_be_cancelled() {
    let mut pair = pair("refused-arrival");
    pair.carry("arrive-three");
    decide_folder(&pair.target, &pair.workspace, "restricted");
    let refused = pair.app.request(
        "move.materialize",
        json!({"moveId":"arrive-three","idempotencyKey":"materialize-three"}),
    );
    assert_eq!(refused["error"]["data"]["moveReason"], "folder_not_trusted");
    assert_eq!(refused["error"]["data"]["side"], "target");
    // Nothing was made: no worktree, and the move is as it was, still to be carried on or ended.
    assert!(!pair.clone.join(".test-worktrees").exists());
    let held = pair
        .to
        .call("move.status", json!({"moveId":"arrive-three"}));
    assert_eq!(held["moves"][0]["state"], "received");
    let cancelled = pair.to.call(
        "move.cancel",
        json!({"moveId":"arrive-three","idempotencyKey":"cancel-three"}),
    );
    assert_eq!(cancelled["state"], "cancelled");
}

#[test]
fn a_transcript_that_is_not_one_ends_the_move_and_leaves_no_worktree() {
    let mut pair = pair("hostile-transcript");
    pair.carry_with("arrive-four", Some(b"{\"version\":99,\"messages\":[]}"));
    pair.app.call(
        "move.materialize",
        json!({"moveId":"arrive-four","idempotencyKey":"materialize-four"}),
    );
    let ended = updated(&mut pair.to, "arrive-four", "cancelled");
    assert_eq!(ended["reason"], "failed");
    assert!(!pair.clone.join(".test-worktrees").exists());
    // A step asked of a move that is over answers what it is, and starts nothing.
    let late = pair.to.request(
        "move.start",
        json!({"moveId":"arrive-four","commitSeq":"1","continue":false,"idempotencyKey":"start-four"}),
    );
    assert!(late.get("error").is_some(), "{late}");
}

#[test]
fn start_is_asked_again_after_it_started_and_answers_the_same_and_a_move_that_has_not_arrived_is_refused()
 {
    let mut pair = pair("start-again");
    pair.carry("arrive-five");
    let early = pair.to.request(
        "move.start",
        json!({"moveId":"arrive-five","commitSeq":"1","continue":false,"idempotencyKey":"start-early"}),
    );
    assert!(early.get("error").is_some(), "{early}");
    pair.materialize("arrive-five", true);
    pair.from.call(
        "move.commit",
        json!({"moveId":"arrive-five","idempotencyKey":"commit-five"}),
    );
    let seq = updated(&mut pair.from, "arrive-five", "committed")["commitSeq"]
        .as_str()
        .unwrap()
        .to_owned();
    let params = json!({"moveId":"arrive-five","commitSeq":seq,"continue":false,
        "idempotencyKey":"start-five"});
    assert_eq!(
        pair.to.call("move.start", params.clone())["state"],
        "starting"
    );
    updated(&mut pair.to, "arrive-five", "started");
    // The same request again is the same answer; another key finds it started already.
    assert_eq!(
        pair.to.call("move.start", params.clone())["state"],
        "starting"
    );
    let mut again = params;
    again["idempotencyKey"] = json!("start-five-again");
    assert_eq!(pair.to.call("move.start", again)["state"], "started");
}
