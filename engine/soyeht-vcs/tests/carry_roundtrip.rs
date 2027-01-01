//! The target's tree equals the source's, file for file and index for index, and the source's
//! folder is not touched.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, CaptureRequest, capture};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

fn assert_same(pair: &Pair, arrival: &Arrival) {
    assert_eq!(
        index_of(&pair.source),
        index_of(&arrival.worktree),
        "index for index"
    );
    assert_eq!(
        status_of(&pair.source),
        status_of(&arrival.worktree),
        "status"
    );
    assert_eq!(
        visible_files(&pair.source),
        visible_files(&arrival.worktree),
        "file for file"
    );
}

#[test]
fn a_clean_branch_arrives_as_it_is() {
    let pair = pair();
    let arrival = carry_over(&pair, &rules());
    assert!(arrival.capture.work.is_none());
    assert!(
        arrival.capture.bundle_bytes.is_none(),
        "origin has everything"
    );
    assert_eq!(
        arrival.received.head,
        git(&pair.source, &["rev-parse", "HEAD"])
    );
    assert_same(&pair, &arrival);
}

#[test]
fn staged_unstaged_and_new_files_arrive_as_they_were() {
    let pair = pair();
    let source = &pair.source;
    write(source, "a.txt", "one\nTWO\nthree\n");
    git(source, &["add", "a.txt"]);
    write(source, "a.txt", "one\nTWO\nthree\nfour\n");
    write(source, "dir/b.txt", "bee changed\n");
    fs::remove_file(source.join("run.sh")).unwrap();
    write(source, "new/c.txt", "see\n");
    write(source, "staged-new.txt", "added\n");
    git(source, &["add", "staged-new.txt"]);
    write(source, "staged-new.txt", "added and edited\n");
    write(source, "build/out.bin", "ignored\n");
    let arrival = carry_over(&pair, &rules());
    assert!(arrival.capture.staged.is_some() && arrival.capture.work.is_some());
    assert_eq!(arrival.capture.left_behind.ignored, 1);
    assert_same(&pair, &arrival);
    let after = status_of(&arrival.worktree);
    for line in [
        "MM a.txt",
        " M dir/b.txt",
        " D run.sh",
        "AM staged-new.txt",
        "?? new/c.txt",
    ] {
        assert!(after.contains(line), "{line} in {after}");
    }
}

/// Git trusts the size and times its index recorded for a file only when the file is older than
/// the index; one written in the index's own second or later is read again. The move reads a copy
/// of the index, and a copy dated later than the index would take such a change for none. The two
/// writes are given one modification time here, so the test does not depend on the clock.
#[test]
fn a_change_made_in_the_second_the_index_was_written_travels_with_the_move() {
    let pair = pair();
    let source = &pair.source;
    // The change time of a file cannot be set, so git is told not to read it.
    git(source, &["config", "core.trustctime", "false"]);
    let file = source.join("a.txt");
    let written = SystemTime::now() - Duration::from_secs(60);
    let same_size_at_that_time = |content: &str| {
        write(source, "a.txt", content);
        set_modified(&file, written);
    };
    same_size_at_that_time("one\nTWO\nthree\n");
    git(source, &["add", "a.txt"]);
    set_modified(&source.join(".git/index"), written);
    same_size_at_that_time("one\nTWO\nTHREE\n");
    let arrival = carry_over(&pair, &rules());
    assert_eq!(
        fs::read_to_string(arrival.worktree.join("a.txt")).unwrap(),
        "one\nTWO\nTHREE\n",
        "the unstaged change arrives"
    );
    same_size_at_that_time("one\nTWO\nThree\n");
    assert!(!arrival.capture.unchanged(source, &rules()).unwrap());
    assert!(!arrival.capture.confirm(source, &rules()).unwrap());
    same_size_at_that_time("one\nTWO\nTHREE\n");
    assert!(arrival.capture.unchanged(source, &rules()).unwrap());
    assert_same(&pair, &arrival);
}

fn set_modified(path: &Path, time: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

#[cfg(unix)]
#[test]
fn links_modes_and_type_changes_travel_as_they_are() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let pair = pair();
    let source = &pair.source;
    symlink("a.txt", source.join("alias")).unwrap();
    git(source, &["add", "alias"]);
    git(source, &["commit", "-q", "-m", "link"]);
    git(source, &["push", "-q", "origin", "main"]);
    git(&pair.target, &["pull", "-q"]);
    fs::remove_file(source.join("alias")).unwrap();
    symlink("dir/b.txt", source.join("alias")).unwrap();
    fs::set_permissions(source.join("a.txt"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(source.join("dir/b.txt")).unwrap();
    symlink("../a.txt", source.join("dir/b.txt")).unwrap();
    symlink("loose", source.join("untracked-link")).unwrap();
    let arrival = carry_over(&pair, &rules());
    assert_same(&pair, &arrival);
    assert_eq!(
        fs::read_link(arrival.worktree.join("untracked-link"))
            .unwrap()
            .to_str(),
        Some("loose")
    );
}

#[test]
fn a_file_that_became_a_folder_and_a_folder_that_became_a_file() {
    let pair = pair();
    let source = &pair.source;
    fs::remove_file(source.join("a.txt")).unwrap();
    write(source, "a.txt/inner.txt", "inside\n");
    fs::remove_dir_all(source.join("dir")).unwrap();
    write(source, "dir", "now a file\n");
    write(source, "intent.txt", "intent to add\n");
    git(source, &["add", "-N", "intent.txt"]);
    let arrival = carry_over(&pair, &rules());
    assert_eq!(visible_files(source), visible_files(&arrival.worktree));
    assert_eq!(
        fs::read_to_string(arrival.worktree.join("dir")).unwrap(),
        "now a file\n"
    );
    assert_eq!(
        fs::read_to_string(arrival.worktree.join("a.txt/inner.txt")).unwrap(),
        "inside\n"
    );
}

#[test]
fn unpushed_commits_travel_in_a_bundle_that_builds_on_origin() {
    let pair = pair();
    let source = &pair.source;
    write(source, "a.txt", "committed here\n");
    commit_all(source, "local one");
    write(source, "local.txt", "second\n");
    commit_all(source, "local two");
    write(source, "a.txt", "committed here\nand more\n");
    write(source, "wip.txt", "new\n");
    let arrival = carry_over(&pair, &rules());
    assert!(arrival.capture.bundle_bytes.is_some());
    assert_eq!(
        git(&pair.target, &["rev-parse", "refs/heads/main"]),
        git(&pair.target, &["rev-parse", "origin/main"])
    );
    assert_eq!(
        git(&arrival.worktree, &["rev-parse", "HEAD"]),
        git(source, &["rev-parse", "HEAD"])
    );
    assert_same(&pair, &arrival);
}

#[test]
fn work_in_a_subfolder_records_where() {
    let pair = pair();
    let folder = pair.source.join("dir");
    write(&pair.source, "dir/b.txt", "changed\n");
    let bundle = pair.lab.path("sub.bundle");
    let request = CaptureRequest {
        folder: &folder,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    let captured = capture(&request, &rules()).unwrap();
    assert_eq!(captured.subfolder, std::path::PathBuf::from("dir"));
    let inspected = carry::inspect(&folder, &rules()).unwrap();
    assert_eq!(inspected.subfolder, std::path::PathBuf::from("dir"));
}

#[test]
fn the_sources_folder_index_and_branches_are_not_touched() {
    let pair = pair();
    let source = &pair.source;
    write(source, "a.txt", "changed\n");
    git(source, &["add", "a.txt"]);
    write(source, "a.txt", "changed again\n");
    write(source, "new.txt", "new\n");
    let before = fingerprint(source);
    let arrival = carry_over(&pair, &rules());
    assert_eq!(before, fingerprint(source));
    assert!(
        carry::capture(
            &CaptureRequest {
                folder: source,
                move_id: "second",
                bundle: &pair.lab.path("b2")
            },
            &rules()
        )
        .is_ok()
    );
    assert_eq!(before, fingerprint(source));
    let references = git(source, &["for-each-ref", "refs/soyeht"]);
    assert!(references.contains(&format!("refs/soyeht/move/{MOVE_ID}/work")));
    assert!(references.contains(&format!("refs/soyeht/move/{MOVE_ID}/staged")));
    assert!(arrival.capture.confirm(source, &rules()).unwrap());
    assert_eq!(before, fingerprint(source));
    let moved = git(
        source,
        &["rev-parse", &format!("refs/soyeht/moved/{MOVE_ID}")],
    );
    assert_eq!(Some(moved), arrival.capture.work);
    // The note's commit is one object: the tree of the work, the head as its parent.
    let parent = git(
        source,
        &["rev-parse", &format!("refs/soyeht/moved/{MOVE_ID}^")],
    );
    assert_eq!(parent, arrival.capture.head);
}

#[test]
fn a_change_after_the_capture_is_seen() {
    let pair = pair();
    let source = &pair.source;
    write(source, "a.txt", "changed\n");
    let bundle = pair.lab.path("c.bundle");
    let request = CaptureRequest {
        folder: source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    let captured = capture(&request, &rules()).unwrap();
    assert!(captured.unchanged(source, &rules()).unwrap());
    write(source, "untracked.txt", "x\n");
    assert!(!captured.unchanged(source, &rules()).unwrap());
    assert!(!captured.confirm(source, &rules()).unwrap());
    assert!(
        git(source, &["for-each-ref", "refs/soyeht/moved"]).is_empty(),
        "no note for a move that did not happen"
    );
    fs::remove_file(source.join("untracked.txt")).unwrap();
    assert!(captured.unchanged(source, &rules()).unwrap());
    write(source, "a.txt", "changed twice\n");
    assert!(!captured.unchanged(source, &rules()).unwrap());
    write(source, "a.txt", "changed\n");
    git(source, &["commit", "-q", "-am", "committed"]);
    assert!(
        !captured.unchanged(source, &rules()).unwrap(),
        "the head moved"
    );
}

#[test]
fn the_references_a_captured_move_made_go_by_its_id() {
    let pair = pair();
    write(&pair.source, "a.txt", "changed\n");
    let arrival = carry_over(&pair, &rules());
    assert!(arrival.capture.confirm(&pair.source, &rules()).unwrap());
    let moves = [MOVE_ID.to_owned()].into();
    let removed = carry::delete_references(&pair.source, &rules(), &moves).unwrap();
    assert_eq!(removed, 2, "the work, and the note");
    assert!(git(&pair.source, &["for-each-ref", "refs/soyeht"]).is_empty());
}

fn sparse_pair() -> Pair {
    let pair = pair();
    let source = &pair.source;
    write(source, "in_cone/keep.txt", "keep\n");
    write(source, "out_cone/stay.txt", "stay\n");
    commit_all(source, "cone files");
    git(source, &["push", "-q", "origin", "main"]);
    git(&pair.target, &["pull", "-q"]);
    pair
}

#[test]
fn sparse_checkout_keeps_skip_worktree_files_and_carries_outside_cone_files() {
    for sparse_index in [false, true] {
        let pair = sparse_pair();
        let source = &pair.source;
        let init: &[&str] = if sparse_index {
            &["sparse-checkout", "init", "--cone", "--sparse-index"]
        } else {
            &["sparse-checkout", "init", "--cone"]
        };
        git(source, init);
        git(source, &["sparse-checkout", "set", "in_cone"]);
        assert!(!source.join("out_cone/stay.txt").exists());
        assert!(source.join("in_cone/keep.txt").exists());

        let clean = capture_now(&pair);
        assert!(
            clean.work.is_none(),
            "clean sparse checkout (sparse_index={sparse_index}) must not create work commit"
        );

        write(source, "in_cone/keep.txt", "edited\n");
        write(source, "out_cone/extra.txt", "extra\n");
        let arrival = carry_over(&pair, &rules());
        assert_eq!(
            fs::read_to_string(arrival.worktree.join("out_cone/stay.txt")).unwrap(),
            "stay\n"
        );
        assert_eq!(
            fs::read_to_string(arrival.worktree.join("dir/b.txt")).unwrap(),
            "bee\n"
        );
        assert_eq!(
            fs::read_to_string(arrival.worktree.join("in_cone/keep.txt")).unwrap(),
            "edited\n"
        );
        assert_eq!(
            fs::read_to_string(arrival.worktree.join("out_cone/extra.txt")).unwrap(),
            "extra\n"
        );
    }
}

#[test]
fn a_sparse_target_gets_every_file_and_keeps_its_setting() {
    for (index, edited) in [
        ("--no-sparse-index", true),
        ("--sparse-index", true),
        ("--sparse-index", false),
    ] {
        let pair = sparse_pair();
        git(&pair.target, &["sparse-checkout", "init", "--cone", index]);
        git(&pair.target, &["sparse-checkout", "set", "in_cone"]);
        assert!(!pair.target.join("out_cone/stay.txt").exists());
        if edited {
            write(&pair.source, "out_cone/stay.txt", "edited\n");
            write(&pair.source, "out_cone/extra.txt", "extra\n");
        }
        let arrival = carry_over(&pair, &rules());
        let read = |name: &str| fs::read_to_string(arrival.worktree.join(name)).ok();
        let stay = if edited { "edited\n" } else { "stay\n" };
        assert_eq!(read("out_cone/stay.txt").as_deref(), Some(stay));
        assert_eq!(read("out_cone/extra.txt").is_some(), edited);
        assert_eq!(read("in_cone/keep.txt").as_deref(), Some("keep\n"));
        let setting = ["config", "--bool", "core.sparseCheckout"];
        assert_eq!(git(&pair.target, &setting), "true");
    }
}

#[test]
fn an_updated_submodule_arrives_as_its_new_commit() {
    for staged in [true, false] {
        carry_an_updated_submodule(staged);
    }
}

fn carry_an_updated_submodule(staged: bool) {
    let pair = pair();
    let source = &pair.source;
    let inside = add_library(&pair);
    git(&pair.target, &["pull", "-q"]);

    write(&inside, "lib.txt", "v2\n");
    commit_all(&inside, "v2");
    let new_oid = git(&inside, &["rev-parse", "HEAD"]);
    git(&inside, &["push", "-q", "origin", "HEAD:main"]);
    if staged {
        git(source, &["add", "vendor/library"]);
    }

    let rules = rules();
    let bundle = pair.lab.path("sub.bundle");
    let request = CaptureRequest {
        folder: source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    let captured = capture(&request, &rules).unwrap();
    let received = carry::receive(
        &pair.target,
        &rules,
        MOVE_ID,
        &captured.manifest(),
        captured.bundle_bytes.map(|_| bundle.as_path()),
    )
    .unwrap();
    let plan = carry::plan_branch(&pair.target, &rules, &received).unwrap();
    plan.create(&pair.target, &rules, &received).unwrap();
    let worktree = pair.lab.path("sub-arrival");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            worktree.to_str().unwrap(),
            &plan.name,
        ],
    );
    git(&worktree, &["submodule", "update", "--init", "-q"]);
    write(&worktree.join("vendor/library"), "dirty.txt", "local\n");

    carry::apply(&worktree, &rules, &received).unwrap();
    let entry = git(&worktree, &["ls-files", "-s", "vendor/library"]);
    assert!(entry.contains(&new_oid), "expected {new_oid} in {entry}");
}

#[test]
fn capture_bundles_pinned_head_even_if_branch_advances_before_bundling() {
    use std::sync::OnceLock;

    static RACE_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    fn race_probe() -> soyeht_platform::git::Probe {
        probe_prepending(RACE_DIR.get().unwrap())
    }

    let pair = pair();
    write(&pair.source, "local.txt", "v1\n");
    commit_all(&pair.source, "local v1");
    let h1 = git(&pair.source, &["rev-parse", "HEAD"]);
    let tree = git(&pair.source, &["rev-parse", "HEAD^{tree}"]);
    let h2 = git(&pair.source, &["commit-tree", &tree, "-p", &h1, "-m", "v2"]);
    let bin = pair.lab.path("race-bin");
    let advance = format!(
        "case \" $* \" in *\" bundle create \"*) '{}' -C '{}' update-ref refs/heads/main '{h2}' ;; esac",
        real_git_path().display(),
        pair.source.display(),
    );
    wrap_git(&bin, &advance);
    RACE_DIR.set(bin).unwrap();

    let mut race_rules = rules();
    race_rules.environment = race_probe;
    let bundle = pair.lab.path("race.bundle");
    let captured = capture(
        &CaptureRequest {
            folder: &pair.source,
            move_id: MOVE_ID,
            bundle: &bundle,
        },
        &race_rules,
    )
    .unwrap();
    assert_eq!(captured.head, h1);
    let received = carry::receive(
        &pair.target,
        &rules(),
        MOVE_ID,
        &captured.manifest(),
        Some(&bundle),
    )
    .unwrap();
    assert_eq!(received.head, h1);
    assert!(
        !git(&pair.source, &["for-each-ref", "refs/soyeht"])
            .contains(&format!("refs/soyeht/move/{MOVE_ID}/head"))
    );
}
