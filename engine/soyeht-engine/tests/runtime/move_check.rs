//! `move.check` over the wire (contract 26, section 7.2): the refusals, the warnings and what the
//! sheet shows, against real git folders.

use super::*;

pub(crate) fn git(directory: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    without_developer_git_config(&mut command);
    let output = command
        .current_dir(directory)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A bare origin and a clone of it with one commit pushed, in `base`; the clone's path.
pub(crate) fn clone_of_origin(base: &Path) -> (PathBuf, PathBuf) {
    let origin = base.join("origin.git");
    let work = base.join("work");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--bare", "-b", "main"]);
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-b", "main"]);
    git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    fs::write(work.join("a.txt"), "one\n").unwrap();
    fs::write(work.join(".gitignore"), "target/\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "first"]);
    git(&work, &["push", "origin", "main"]);
    (origin, work)
}

pub(super) fn check(client: &mut Client, pane: &str) -> Value {
    client.call("move.check", json!({"paneId":pane}))
}

pub(super) fn reasons(answer: &Value) -> Vec<String> {
    answer["refusals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["reason"].as_str().unwrap().to_owned())
        .collect()
}

/// An agent pane in a new workspace over `folder`.
pub(crate) fn agent_over(
    rig: &Rig,
    client: &mut Client,
    folder: &Path,
    key: &str,
) -> (String, String) {
    agent_over_with(rig, client, folder, key, &["--modes", "config"])
}

/// [`agent_over`] with the fake agent started with `arguments`.
pub(crate) fn agent_over_with(
    rig: &Rig,
    client: &mut Client,
    folder: &Path,
    key: &str,
    arguments: &[&str],
) -> (String, String) {
    let workspace = client.add_workspace(folder, key);
    rig.install_fake_harness_with(arguments);
    let pane = create_agent_pane(client, &json!(workspace), "test-agent");
    wait_until("the agent session", || {
        client.pane(&pane)["agent"]["sessionId"].is_string()
    });
    (workspace, pane)
}

#[test]
fn a_clean_clone_is_movable_and_the_sheet_says_what_travels() {
    let rig = Rig::new();
    let base = rig.path.join("move-check");
    let (origin, work) = clone_of_origin(&base);
    fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
    fs::write(work.join("new.txt"), "new\n").unwrap();
    fs::write(work.join(".env"), "SECRET=1\n").unwrap();
    fs::create_dir_all(work.join("target")).unwrap();
    fs::write(work.join("target/out.bin"), "x").unwrap();
    let mut client = rig.client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "clean");

    let answer = check(&mut client, &pane);
    assert_eq!(answer["movable"], true, "{answer}");
    assert_eq!(reasons(&answer), Vec::<String>::new());
    assert_eq!(answer["warnings"], json!([]));
    let summary = &answer["summary"];
    assert_eq!(summary["branch"], "main");
    assert_eq!(summary["head"], git(&work, &["rev-parse", "HEAD"]));
    let canonical = soyeht_platform::fs::canonicalize(&origin).unwrap();
    assert_eq!(
        summary["repoKey"],
        format!("file:{}", canonical.to_string_lossy())
    );
    assert_eq!(summary["changedFiles"], 1);
    assert_eq!(summary["newFiles"], 1);
    assert_eq!(summary["leftBehind"]["secret"]["names"], json!([".env"]));
    assert_eq!(summary["leftBehind"]["secret"]["count"], 1);
    assert_eq!(summary["leftBehind"]["ignored"], 1);
    assert_eq!(summary["harness"], "test-agent");
    assert_eq!(summary["turnRunning"], false);
    assert_eq!(summary["nativeLikely"], false);
    assert!(summary.get("subfolder").is_none());
    // The check only reads: the folder is as it was left.
    assert_eq!(git(&work, &["status", "--porcelain"]).lines().count(), 3);
}

#[test]
fn another_pane_in_the_folder_is_a_warning_not_a_refusal() {
    let rig = Rig::new();
    let (_, work) = clone_of_origin(&rig.path.join("move-check-shared"));
    let mut client = rig.client();
    let (workspace, pane) = agent_over(&rig, &mut client, &work, "shared");
    let first = check(&mut client, &pane);
    assert_eq!(first["warnings"], json!([]));
    client.call(
        "pane.create",
        json!({"workspaceId":workspace,"mode":"terminal","idempotencyKey":"beside"}),
    );
    let answer = check(&mut client, &pane);
    assert_eq!(answer["movable"], true, "{answer}");
    assert_eq!(answer["warnings"][0]["kind"], "folder_shared");
}

#[test]
fn a_folder_git_cannot_carry_is_refused_with_the_reason() {
    let rig = Rig::new();
    let base = rig.path.join("move-check-refused");
    let mut client = rig.client();

    let plain = base.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let (_, pane) = agent_over(&rig, &mut client, &plain, "plain");
    let answer = check(&mut client, &pane);
    assert_eq!(answer["movable"], false);
    assert_eq!(reasons(&answer), ["no_repository"]);
    assert!(answer.get("summary").is_none());

    let (_, lonely) = clone_of_origin(&base.join("lonely"));
    git(&lonely, &["remote", "remove", "origin"]);
    let (_, pane) = agent_over(&rig, &mut client, &lonely, "lonely");
    assert_eq!(reasons(&check(&mut client, &pane)), ["no_origin"]);

    let (_, detached) = clone_of_origin(&base.join("detached"));
    git(&detached, &["checkout", "--detach"]);
    let (_, pane) = agent_over(&rig, &mut client, &detached, "detached");
    assert_eq!(reasons(&check(&mut client, &pane)), ["detached_head"]);

    let (_, busy) = clone_of_origin(&base.join("busy"));
    fs::write(
        busy.join(".git/MERGE_HEAD"),
        git(&busy, &["rev-parse", "HEAD"]),
    )
    .unwrap();
    let (_, pane) = agent_over(&rig, &mut client, &busy, "busy");
    let answer = check(&mut client, &pane);
    assert_eq!(reasons(&answer), ["git_busy"]);
    assert_eq!(answer["refusals"][0]["subject"], "merge");
}

#[test]
fn only_an_agent_pane_that_exists_can_move() {
    let rig = Rig::new();
    let mut client = rig.client();
    let (_, terminal) = client.create_in(&rig.path, "a-terminal");
    let answer = check(&mut client, &terminal);
    assert_eq!(answer["movable"], false);
    assert_eq!(reasons(&answer), ["not_an_agent_pane"]);

    let missing = client.request("move.check", json!({"paneId":Uuid::new_v4().to_string()}));
    assert_eq!(missing["error"]["data"]["kind"], "not_found");
}

#[test]
fn a_running_turn_is_refused_and_the_sheet_says_so() {
    let rig = Rig::new();
    let (_, work) = clone_of_origin(&rig.path.join("move-check-turn"));
    let mut client = rig.client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "turn");
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"silent-no-output","idempotencyKey":"hold-turn"}),
    );
    client.wait_state(&pane, "working");
    let answer = check(&mut client, &pane);
    assert_eq!(answer["movable"], false, "{answer}");
    assert!(reasons(&answer).contains(&"turn_running".to_owned()));
    assert_eq!(answer["summary"]["turnRunning"], true);
}
