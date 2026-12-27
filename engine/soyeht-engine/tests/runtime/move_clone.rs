//! A move to a computer that has no project of the repository (contract 26, section 5.2, slice
//! M11): the target clones the origin with its own access, trusts the folder the person agreed to
//! trust, and the arrival goes on as in any other project. Two real engines; the origin is a path,
//! which only a test may clone (`test-clone-local-origins`).

use super::move_arrival::{Pair, checked_out, pair};
use super::move_source::{prepare, status, updated};
use super::*;

/// A pair whose target may clone an origin that is a path, and a move carried to be cloned.
pub(super) fn pair_to_clone(name: &str, id: &str) -> Pair {
    let mut pair = pair(name);
    fs::write(pair.target.path.join("test-clone-local-origins"), "").unwrap();
    pair.carry_to_clone(id);
    pair
}

/// The projects this engine's folder of clones holds.
fn clones(pair: &Pair) -> Vec<PathBuf> {
    let projects = pair.target.path.join("projects");
    match fs::read_dir(projects) {
        Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    }
}

#[test]
fn a_target_with_no_project_of_the_repository_clones_it_and_the_move_arrives_there() {
    let mut pair = pair_to_clone("clone-arrival", "clone-one");
    let held = status(&mut pair.to, "clone-one");
    assert_eq!(held["state"], "received");
    assert!(
        clones(&pair).is_empty(),
        "nothing is cloned before the person agrees"
    );
    let arrived = pair.materialize("clone-one", true);
    let created = arrived["workspaceId"].as_str().unwrap().to_owned();
    assert_ne!(created, pair.workspace);
    let folders = clones(&pair);
    assert_eq!(folders.len(), 1, "{folders:?}");
    assert!(folders[0].join(".git").exists());
    // The folder was reserved first and filled in place: nothing else is left beside it.
    // The origin of this rig is a path, which Windows writes with separators no address has.
    if cfg!(not(windows)) {
        assert_eq!(folders[0].file_name().unwrap(), "origin", "{folders:?}");
    }
    // The arrival is on a move branch of the new project, with the work that travelled.
    let pane = arrived["paneId"].as_str().unwrap();
    let view = pair.to.pane(pane);
    let worktree = PathBuf::from(view["cwd"].as_str().unwrap());
    assert_eq!(checked_out(&worktree.join("new.txt")), "new\n");
    let workspaces = pair.to.call("workspace.list", json!({}));
    let ours = workspaces["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["workspaceId"] == created.as_str());
    assert!(ours, "{workspaces}");
}

#[test]
fn a_clone_waits_for_the_person_to_trust_the_folder() {
    let mut pair = pair_to_clone("clone-untrusted", "clone-two");
    let refused = pair.app.request(
        "move.materialize",
        json!({"moveId":"clone-two","idempotencyKey":"materialize-two"}),
    );
    assert_eq!(refused["error"]["data"]["moveReason"], "folder_not_trusted");
    assert!(clones(&pair).is_empty());
    assert_eq!(status(&mut pair.to, "clone-two")["state"], "received");
}

#[test]
fn a_clone_that_fails_ends_the_move_and_leaves_no_project() {
    let mut pair = pair_to_clone("clone-failing", "clone-three");
    // The origin the source named is gone by the time the target reaches for it.
    fs::remove_dir_all(&pair.origin).unwrap();
    pair.app.call(
        "move.materialize",
        json!({"moveId":"clone-three","trustWorktree":true,"idempotencyKey":"materialize-three"}),
    );
    let ended = pair.to.wait_for_notification("move.updated", |params| {
        params["moveId"] == "clone-three" && params["state"] == "cancelled"
    });
    assert_eq!(ended["reason"], "clone_failed", "{ended}");
    assert!(clones(&pair).is_empty(), "{:?}", clones(&pair));
}

#[test]
fn an_origin_that_is_a_path_is_not_cloned_by_a_shipped_engine() {
    let mut pair = pair("clone-path");
    prepare(&mut pair.from, &pair.pane, "clone-four");
    let manifest = updated(&mut pair.from, "clone-four", "prepared")["manifest"].clone();
    let response = pair.to.request(
        "move.receive",
        json!({"moveId":"clone-four","manifest":manifest,"clone":true,
            "peer":{"engineId":"engine-a","name":"Studio"},"idempotencyKey":"receive-four"}),
    );
    assert_eq!(
        response["error"]["data"]["moveReason"],
        "repository_not_found"
    );
    assert!(clones(&pair).is_empty());
}

#[test]
fn the_target_check_says_cloneable_only_for_the_address_of_a_remote_repository() {
    let mut pair = pair("clone-check");
    let mut ask = |origin: &str| {
        pair.to.call(
            "move.target.check",
            json!({"repoKey":"host/other/project","origin":origin,
                "harness":"test-agent","estimatedBytes":"1000"}),
        )
    };
    for remote in [
        "https://example.com/team/app.git",
        "git@example.com:team/app.git",
    ] {
        assert_eq!(ask(remote)["cloneable"], true, "{remote}");
    }
    for local in [
        "/srv/git/app.git",
        "file:///srv/git/app.git",
        "ext::sh -c id",
        "-oProxy=x",
    ] {
        assert!(ask(local)["cloneable"].is_null(), "{local}");
    }
}

#[test]
fn a_clone_cut_short_by_a_stop_leaves_no_folder_and_frees_no_name_that_git_may_still_write() {
    let mut pair = pair_to_clone("clone-stopped", "clone-stop");
    fs::write(pair.target.path.join("test-move-clone-delay-ms"), "600000").unwrap();
    pair.app.call(
        "move.materialize",
        json!({"moveId":"clone-stop","trustWorktree":true,"idempotencyKey":"materialize-stop"}),
    );
    // The clone is whole and waits for its name: it sits in the folder of the move's own, which the
    // move's row names, and no project of the origin's name exists.
    // The engine says when git has exited: git makes `.git` first and writes for a while after. A
    // stop while git still runs is `move_clone_crash`'s.
    let staging = pair.target.path.join("projects/.soyeht-clone-clone-stop");
    let whole = pair.target.path.join("test-move-clone-reached");
    wait_until("the clone is whole in the folder of its own", || {
        whole.exists()
    });
    assert!(staging.join(".git").exists());
    assert!(!pair.target.path.join("projects/origin").exists());
    fs::remove_file(pair.target.path.join("test-move-clone-delay-ms")).unwrap();
    pair.target.kill_engine();
    start_ends_the_clone(&mut pair, "clone-stop", &staging);
}

/// Starts the target again after it stopped in the middle of the clone of move `id`: the move
/// ends as interrupted, and nothing is left in the projects folder, so the name is free.
pub(super) fn start_ends_the_clone(pair: &mut Pair, id: &str, staging: &Path) {
    pair.target.start();
    let mut client = pair.target.subscribed_client();
    wait_until("the next start ends the move that was cloning", || {
        status(&mut client, id)["state"] == "cancelled"
    });
    assert_eq!(status(&mut client, id)["reason"], "interrupted");
    wait_until("the folder of the move is removed", || !staging.exists());
    assert!(
        fs::read_dir(pair.target.path.join("projects"))
            .unwrap()
            .next()
            .is_none(),
        "nothing is left in the projects folder"
    );
}
