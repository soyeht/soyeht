//! The target's side of a move over the wire, second half (contract 26, sections 5.2, 6 and 8.1):
//! `move.materialize`, the arrival pane that nothing runs in, `move.start` after the source
//! committed, and `move.cancel` of an arrival. Two real engines over real git repositories; the
//! carrier's part is played by the test.

use super::language_and_project_search::decide_folder;
use super::move_check::{agent_over_with, git};
use super::move_source::{assert_harness_ready, dirty_clone, part_bytes, prepare, updated};
use super::move_target::{names_in, put_params, send_part};
use super::*;

/// A source with unpushed and uncommitted work and a conversation, and a target that has a clone
/// of the same origin open and trusted.
pub(super) struct Pair {
    /// Its engine runs as long as the test does.
    pub(super) source: Rig,
    pub(super) from: Client,
    pub(super) pane: String,
    pub(super) work: PathBuf,
    pub(super) target: Rig,
    pub(super) to: Client,
    pub(super) app: Client,
    pub(super) workspace: String,
    pub(super) clone: PathBuf,
    /// The origin of the repository, a bare repository of the source's rig.
    pub(super) origin: PathBuf,
}

/// How one engine of a pair runs its test agent.
pub(super) struct Side<'a> {
    /// The arguments of the fake agent.
    pub(super) arguments: &'a [&'a str],
    /// What its engine declares of where the harness keeps its sessions: `Some` of how a source's
    /// version is accepted (`same` or `never`), none for a harness that declares nothing.
    pub(super) layout: Option<&'a str>,
}

pub(super) const PLAIN: Side<'static> = Side {
    arguments: &["--modes", "config"],
    layout: None,
};

pub(super) fn pair(name: &str) -> Pair {
    pair_with(name, &PLAIN, &PLAIN)
}

/// Declares, in `rig`, that the test agent keeps its sessions in the folders of its state directory.
fn declare_sessions(rig: &Rig, accepts: &str) {
    let declaration = json!({"harness":"test-agent","sessions":rig.path.join("native"),
        "files":[{"name":"session.json","required":true}],"accepts":accepts});
    fs::write(
        rig.path.join("test-session-layout"),
        serde_json::to_vec(&declaration).unwrap(),
    )
    .unwrap();
}

impl Pair {
    /// Where the source keeps the sessions of the test agent.
    pub(super) fn source_sessions(&self) -> PathBuf {
        self.source.path.join("native")
    }
}

pub(super) fn pair_with(name: &str, from_side: &Side<'_>, to_side: &Side<'_>) -> Pair {
    pair_in(name, from_side, to_side, |_| Vec::new())
}

/// [`pair_with`] with variables set for the target's engine, made from the source's rig (which
/// exists first, so a file they name can live in it).
pub(super) fn pair_in(
    name: &str,
    from_side: &Side<'_>,
    to_side: &Side<'_>,
    target_environment: impl FnOnce(&Rig) -> Vec<(String, String)>,
) -> Pair {
    let source = Rig::new();
    from_side
        .layout
        .iter()
        .for_each(|accepts| declare_sessions(&source, accepts));
    let work = dirty_clone(&source, name);
    fs::write(work.join("local.txt"), "local\n").unwrap();
    git(&work, &["add", "local.txt"]);
    git(&work, &["commit", "-m", "local"]);
    let mut from = source.subscribed_client();
    let (_, pane) = agent_over_with(&source, &mut from, &work, name, from_side.arguments);
    from.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"hello","idempotencyKey":format!("hello-{name}")}),
    );
    wait_until("the conversation", || {
        transcript_items(&mut from, &pane).len() >= 2
    });
    let environment = target_environment(&source);
    let environment: Vec<(&str, &str)> = environment
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let target = source.alongside_with(&environment);
    to_side
        .layout
        .iter()
        .for_each(|accepts| declare_sessions(&target, accepts));
    let clone = target.path.join(format!("{name}-target"));
    let origin = source.path.join(name).join("origin.git");
    git(
        &target.path,
        &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
    );
    let mut to = target.subscribed_client();
    let (workspace, _) = agent_over_with(
        &target,
        &mut to,
        &clone,
        &format!("{name}-t"),
        to_side.arguments,
    );
    decide_folder(&target, &workspace, "trusted");
    let app = target.client();
    Pair {
        source,
        from,
        pane,
        work,
        target,
        to,
        app,
        workspace,
        clone,
        origin,
    }
}

impl Pair {
    /// The source prepares, and the target receives every part.
    pub(super) fn carry(&mut self, id: &str) -> Value {
        self.carry_with(id, None)
    }

    /// The same, with `transcript` in place of the conversation the source packed: what a stranger
    /// who made its own manifest would send.
    fn carry_with(&mut self, id: &str, transcript: Option<&[u8]>) -> Value {
        self.carry_stranger(id, transcript.map(|bytes| ("transcript", bytes)))
    }

    /// The same, with the artifact of `kind` replaced by `bytes`.
    pub(super) fn carry_stranger(&mut self, id: &str, stranger: Option<(&str, &[u8])>) -> Value {
        self.carry_as(id, stranger, json!({"workspaceId":self.workspace}))
    }

    /// The same, as a move to a computer that has no project of the repository: it is asked to
    /// clone it.
    pub(super) fn carry_to_clone(&mut self, id: &str) -> Value {
        self.carry_as(id, None, json!({"clone":true}))
    }

    /// The same, with `target` (the project or the clone) as `move.receive` gets it.
    fn carry_as(&mut self, id: &str, stranger: Option<(&str, &[u8])>, target: Value) -> Value {
        prepare(&mut self.from, &self.pane, id);
        let mut manifest = updated(&mut self.from, id, "prepared")["manifest"].clone();
        if let Some((kind, bytes)) = stranger {
            let hash = format!("{:x}", Sha256::digest(bytes));
            for artifact in manifest["artifacts"].as_array_mut().unwrap() {
                if artifact["kind"] == kind {
                    *artifact = json!({"kind":kind,"bytes":bytes.len().to_string(),
                        "sha256":hash,"parts":1,"partHashes":[hash]});
                }
            }
        }
        let mut params = json!({"moveId":id,"manifest":manifest,
            "peer":{"engineId":"engine-a","name":"Studio"},"idempotencyKey":format!("receive-{id}")});
        params
            .as_object_mut()
            .unwrap()
            .extend(target.as_object().unwrap().clone());
        self.to.call("move.receive", params);
        for artifact in manifest["artifacts"].as_array().unwrap() {
            let kind = artifact["kind"].as_str().unwrap();
            for index in 0..artifact["parts"].as_u64().unwrap() {
                let (_, mut bytes) = part_bytes(&mut self.from, id, kind, index);
                if let Some((_, stranger)) = stranger.filter(|(replaced, _)| *replaced == kind) {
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

    pub(super) fn materialize(&mut self, id: &str, trust: bool) -> Value {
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
    let kinds = warning_kinds(&arrived);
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
    assert_eq!(checked_out(&worktree.join("a.txt")), "one\ntwo\n");
    assert_eq!(checked_out(&worktree.join("new.txt")), "new\n");
    assert_eq!(checked_out(&worktree.join("local.txt")), "local\n");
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
    // The pane carries no move once it has started (contract 26, section 9.3): the event names the
    // pane and the computer it came from, and the card is on the pane.
    assert_eq!(done["side"], "target");
    assert_eq!(done["paneId"], pane);
    assert!(done["peer"]["name"].is_string() && done["at"].is_string());
    let view = pair.to.pane(&pane);
    assert!(view.get("move").is_none_or(Value::is_null));
    let kept = arrival_kept(&mut pair, &pane, &done);
    wait_until("the agent of the arrival", || {
        pair.to.pane(&pane)["agent"]["sessionId"].is_string()
    });
    // The package and the prompt of the person's choice ran; the target's row says it is started.
    let row = pair.to.call("move.status", json!({"moveId":"arrive-one"}));
    assert_eq!(row["moves"][0]["state"], "started");
    assert_eq!(row["moves"][0]["continuation"], "package");
    arrival_survives_a_restart(&mut pair, &pane, &kept);
    drop(pair.work);
}

/// What the card says stays on the pane (section 10.2): where from and when, how the conversation
/// continued and what the target warned of. Returns it.
fn arrival_kept(pair: &mut Pair, pane: &str, done: &Value) -> Value {
    let kept = pair.to.pane(pane)["arrival"].clone();
    assert_eq!(kept["moveId"], "arrive-one");
    assert_eq!(kept["peer"], done["peer"]);
    assert!(kept["at"].is_string());
    assert_eq!(kept["continuation"], "package");
    assert_eq!(kept["warnings"][0]["kind"], "branch_in_use");
    kept
}

/// A window that opens after the engine started again finds the same card.
fn arrival_survives_a_restart(pair: &mut Pair, pane: &str, kept: &Value) {
    pair.target.kill_engine();
    pair.target.start();
    let mut again = pair.target.subscribed_client();
    assert_eq!(&again.pane(pane)["arrival"], kept);
}

/// The kinds of the warnings an `arrived` event carries.
fn warning_kinds(arrived: &Value) -> Vec<String> {
    arrived["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["kind"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_cancelled_arrival_takes_its_pane_and_worktree_away_and_a_changed_one_stays() {
    let mut pair = pair("cancel-arrival");
    pair.carry("arrive-two");
    let arrived = pair.materialize("arrive-two", false);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    let kinds = warning_kinds(&arrived);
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
    assert_harness_ready(&mut pair.to, "on the target, after a cancelled arrival");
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
    assert_harness_ready(&mut pair.to, "on the target, after a refused arrival");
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
    assert_harness_ready(&mut pair.to, "on the target, after an arrival that failed");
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

/// The worktrees the moves made in the target's clone (their branches stay: the worktree program
/// removes a worktree and not its branch).
fn worktrees_of_moves(pair: &Pair) -> Vec<String> {
    names_in(&pair.clone.join(".test-worktrees"))
}

/// The text of a file that git wrote, with the line ends of the repository: Git for Windows checks
/// files out with its own.
pub(super) fn checked_out(file: &Path) -> String {
    fs::read_to_string(file).unwrap().replace("\r\n", "\n")
}

fn the_move(pair: &mut Pair, id: &str) -> Value {
    pair.to.call("move.status", json!({"moveId":id}))["moves"][0].clone()
}

/// The worktree of a move that ended with changes in it is kept and the move says so; the person
/// drops the changes, and the move's own row is what removes the worktree by name.
fn kept_then_cleaned(pair: &mut Pair, id: &str, worktree: &Path) {
    pair.to.wait_for_notification("move.updated", |params| {
        params["moveId"] == id && params["reason"] == "worktree_kept"
    });
    assert!(worktree.join("a.txt").exists());
    git(worktree, &["checkout", "--", "."]);
    git(worktree, &["clean", "-fd"]);
    let cleaned = pair.to.call(
        "move.worktree.clean",
        json!({"moveId":id,"idempotencyKey":format!("clean-{id}")}),
    );
    assert_eq!(cleaned["cleaned"], true, "{cleaned}");
    assert!(!worktree.exists());
}

#[test]
fn an_arrival_whose_workspace_was_closed_can_still_be_cancelled_and_cleaned_by_name() {
    let mut pair = pair("closed-workspace");
    pair.carry("arrive-six");
    let arrived = pair.materialize("arrive-six", true);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    let worktree = PathBuf::from(pair.to.pane(&pane)["cwd"].as_str().unwrap());
    // Closing a workspace is the person's: the arrival is not a fence, so nothing refuses it, and
    // the move's own row (not the workspace) says what to remove.
    pair.app.call(
        "workspace.close",
        json!({"workspaceId":pair.workspace,"idempotencyKey":"close-six"}),
    );
    let cancelled = pair.to.call(
        "move.cancel",
        json!({"moveId":"arrive-six","idempotencyKey":"cancel-six"}),
    );
    assert_eq!(cancelled["state"], "cancelled");
    kept_then_cleaned(&mut pair, "arrive-six", &worktree);
}

#[test]
fn an_engine_that_stopped_while_the_work_was_written_removes_it_when_it_starts_again() {
    let mut pair = pair("interrupted-arrival");
    pair.carry("arrive-seven");
    fs::write(pair.target.path.join("test-move-files-delay-ms"), "60000").unwrap();
    let answer = pair.app.call(
        "move.materialize",
        json!({"moveId":"arrive-seven","idempotencyKey":"materialize-seven"}),
    );
    assert_eq!(answer["state"], "materializing");
    // The commits, the branch and the worktree are made and recorded; the files wait.
    wait_until("the last step of the arrival", || {
        pair.target.path.join("test-move-files-reached").exists()
    });
    assert!(!worktrees_of_moves(&pair).is_empty());
    fs::remove_file(pair.target.path.join("test-move-files-delay-ms")).unwrap();
    pair.target.kill_engine();
    pair.target.start();
    let mut to = pair.target.subscribed_client();
    wait_until("the interrupted arrival is cancelled", || {
        let row = to.call("move.status", json!({"moveId":"arrive-seven"}))["moves"][0].clone();
        row["state"] == "cancelled" && row["reason"] == "interrupted"
    });
    // The worktree had no changes yet, so it goes, found by the move's row.
    wait_until("what the arrival made is removed", || {
        worktrees_of_moves(&pair).is_empty()
    });
}

#[test]
fn an_arrival_that_cannot_be_stored_ends_the_move_and_leaves_no_pane_or_session() {
    let mut pair = pair("unstorable-arrival");
    pair.carry("arrive-eight");
    fs::write(pair.target.path.join("test-fail-move-arrival"), "").unwrap();
    let sessions = || names_in(&pair.target.path.join("sessions"));
    let before = sessions();
    pair.app.call(
        "move.materialize",
        json!({"moveId":"arrive-eight","idempotencyKey":"materialize-eight"}),
    );
    let ended = updated(&mut pair.to, "arrive-eight", "cancelled");
    assert_eq!(ended["reason"], "failed");
    assert_eq!(sessions(), before, "no session folder of the pane is left");
    assert!(the_move(&mut pair, "arrive-eight")["paneId"].is_null());
    // The work was written in the worktree, so the cancel keeps it, and the row names it.
    let worktree = pair.clone.join(".test-worktrees").join(
        worktrees_of_moves(&pair)
            .first()
            .expect("the worktree is there"),
    );
    kept_then_cleaned(&mut pair, "arrive-eight", &worktree);
}

#[test]
fn an_arrival_from_full_access_starts_below_full_access() {
    let mut pair = pair("full-access-arrival");
    let applied = pair.from.call(
        "pane.config.set",
        json!({"paneId":pair.pane,"configId":"mode","value":"allow_all","idempotencyKey":"full"}),
    );
    assert_eq!(applied["effective"], "allow_all");
    pair.carry("arrive-nine");
    let arrived = pair.materialize("arrive-nine", true);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    pair.from.call(
        "move.commit",
        json!({"moveId":"arrive-nine","idempotencyKey":"commit-nine"}),
    );
    let seq = updated(&mut pair.from, "arrive-nine", "committed")["commitSeq"]
        .as_str()
        .unwrap()
        .to_owned();
    pair.to.call(
        "move.start",
        json!({"moveId":"arrive-nine","commitSeq":seq,"continue":false,"idempotencyKey":"start-nine"}),
    );
    updated(&mut pair.to, "arrive-nine", "started");
    wait_until("the agent of the arrival", || {
        pair.to.pane(&pane)["agent"]["sessionId"].is_string()
    });
    assert_ne!(super::current_mode(&mut pair.to, &pane), "allow_all");
}

/// What the engine asked the worktree program, in order.
fn wt_calls(pair: &Pair) -> Vec<String> {
    fs::read_to_string(pair.clone.join(".git/test-wt-calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A marker of the test in the target's clone, which the worktree program reads.
fn wt_marker(pair: &Pair, name: &str, text: &str) {
    fs::write(pair.clone.join(".git").join(name), text).unwrap();
}

/// The arrival is asked for and ends `cancelled` with the reason `reason`; the cleanup it starts
/// has run `asked` of the worktree program by then, and the move never says a worktree was kept.
fn fails_with(pair: &mut Pair, id: &str, reason: &str, asked: &[&str]) {
    pair.carry(id);
    pair.app.call(
        "move.materialize",
        json!({"moveId":id,"idempotencyKey":format!("materialize-{id}")}),
    );
    let ended = updated(&mut pair.to, id, "cancelled");
    assert_eq!(ended["reason"], reason, "{ended}");
    wait_until("the cleanup of the failed arrival", || {
        wt_calls(pair) == asked && worktrees_of_moves(pair).is_empty()
    });
    // The cleanup answers under the lock after its work: give a wrong answer the time it needs.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(the_move(pair, id)["reason"], reason);
    assert_eq!(wt_calls(pair), asked, "nothing more was asked");
}

#[test]
fn a_worktree_that_cannot_be_made_ends_the_move_and_the_cleanup_only_looks() {
    let mut pair = pair("step-two-fails");
    wt_marker(&pair, "test-wt-fail", "switch\n");
    // Listing, the failed switch, and the cleanup's listing: no second try to make it.
    fails_with(
        &mut pair,
        "arrive-nine",
        "failed",
        &["list", "switch", "list"],
    );
}

#[test]
fn a_worktree_program_that_cannot_list_ends_the_move_and_is_not_said_to_have_kept_a_worktree() {
    let mut pair = pair("step-two-lists");
    wt_marker(&pair, "test-wt-fail", "list\n");
    fails_with(&mut pair, "arrive-ten", "failed", &["list", "list"]);
}

#[test]
fn an_arrival_that_cannot_record_its_branch_or_its_worktree_ends_the_move_and_leaves_none() {
    for (step, asked) in [
        ("branch", &["list"][..]),
        ("worktree", &["list", "switch", "list", "remove"][..]),
    ] {
        let mut pair = pair(&format!("record-{step}"));
        fs::write(pair.target.path.join("test-fail-move-record"), step).unwrap();
        fails_with(&mut pair, &format!("arrive-{step}"), "failed", asked);
    }
}

#[test]
fn an_engine_that_stopped_while_the_worktree_was_made_finds_it_by_its_branch_and_removes_it() {
    let mut pair = pair("stopped-step-two");
    pair.carry("arrive-eleven");
    // The program makes the worktree and then takes its time to answer.
    wt_marker(&pair, "test-wt-delay-ms", "5000");
    pair.app.call(
        "move.materialize",
        json!({"moveId":"arrive-eleven","idempotencyKey":"materialize-eleven"}),
    );
    wait_until("the worktree to be made", || {
        wt_calls(&pair).iter().any(|call| call == "switch") && !worktrees_of_moves(&pair).is_empty()
    });
    pair.target.kill_engine();
    fs::remove_file(pair.clone.join(".git/test-wt-delay-ms")).unwrap();
    pair.target.start();
    let mut to = pair.target.subscribed_client();
    wait_until("the interrupted arrival is cancelled", || {
        let row = to.call("move.status", json!({"moveId":"arrive-eleven"}))["moves"][0].clone();
        row["state"] == "cancelled" && row["reason"] == "interrupted"
    });
    wait_until("what the arrival made is removed", || {
        worktrees_of_moves(&pair).is_empty()
    });
    std::thread::sleep(Duration::from_millis(500));
    let row = to.call("move.status", json!({"moveId":"arrive-eleven"}))["moves"][0].clone();
    assert_eq!(row["reason"], "interrupted");
    // Made once, found by listing, never made again.
    assert_eq!(
        wt_calls(&pair)
            .iter()
            .filter(|call| *call == "switch")
            .count(),
        1
    );
}
