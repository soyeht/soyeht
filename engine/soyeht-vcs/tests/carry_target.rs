//! The target's side: what a stranger's manifest and bundle may do, the branch table, and the
//! checks of the names before anything is written.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{
    self, BranchKind, CaptureRequest, Error, Manifest, capture, expect_branch, plan_branch, receive,
};
use std::{fs, path::Path};

/// A source with work and an unpushed commit, captured with its bundle.
fn captured(pair: &Pair) -> (carry::Capture, std::path::PathBuf) {
    write(&pair.source, "local.txt", "local\n");
    commit_all(&pair.source, "local");
    write(&pair.source, "a.txt", "staged\n");
    git(&pair.source, &["add", "a.txt"]);
    write(&pair.source, "a.txt", "work\n");
    let bundle = pair.lab.path("move.bundle");
    let request = CaptureRequest {
        folder: &pair.source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    (capture(&request, &rules()).unwrap(), bundle)
}

#[test]
fn a_move_with_no_branch_of_that_name_makes_the_branch() {
    let pair = pair();
    git(&pair.source, &["checkout", "-q", "-b", "feat/new"]);
    write(&pair.source, "a.txt", "work\n");
    let arrival = carry_over(&pair, &rules());
    let plan = plan_branch(&pair.target, &rules(), &arrival.received);
    // The branch exists now, so the same plan read again sees it checked out in the arrival.
    assert_eq!(plan.unwrap().kind, BranchKind::MoveBranch);
    assert_eq!(
        git(&pair.target, &["rev-parse", "feat/new"]),
        arrival.received.head
    );
    assert_eq!(
        git(&arrival.worktree, &["branch", "--show-current"]),
        "feat/new"
    );
}

#[test]
fn a_branch_that_is_behind_and_checked_out_nowhere_moves_to_the_head() {
    let pair = pair();
    git(&pair.target, &["branch", "feat/old", "origin/main"]);
    git(&pair.source, &["checkout", "-q", "-b", "feat/old"]);
    write(&pair.source, "local.txt", "local\n");
    commit_all(&pair.source, "local");
    let (captured, bundle) = (capture_now(&pair), pair.lab.path("move.bundle"));
    let received = receive_bundle(&pair, &captured, &bundle).unwrap();
    let plan = plan_branch(&pair.target, &rules(), &received).unwrap();
    let behind = git(&pair.target, &["rev-parse", "feat/old"]);
    assert_eq!(
        plan.kind,
        BranchKind::Advance {
            from: behind.clone()
        }
    );
    assert_eq!(plan.name, "feat/old");
    plan.create(&pair.target, &rules(), &received).unwrap();
    assert_eq!(git(&pair.target, &["rev-parse", "feat/old"]), received.head);
    // The same step again is the same step.
    plan.create(&pair.target, &rules(), &received).unwrap();
    // A branch that moved since the plan is not overwritten.
    git(&pair.target, &["branch", "-f", "feat/old", &behind]);
    git(
        &pair.target,
        &[
            "commit-tree",
            "-p",
            &behind,
            "-m",
            "x",
            "origin/main^{tree}",
        ],
    );
    let other = git(
        &pair.target,
        &[
            "commit-tree",
            "-p",
            &behind,
            "-m",
            "x",
            "origin/main^{tree}",
        ],
    );
    git(&pair.target, &["branch", "-f", "feat/old", &other]);
    assert_eq!(
        plan.create(&pair.target, &rules(), &received),
        Err(Error::BranchChanged)
    );
}

#[test]
fn a_branch_checked_out_in_the_targets_own_checkout_is_never_touched() {
    let pair = pair();
    write(&pair.target, "target-work.txt", "the person's own work\n");
    let before = fingerprint(&pair.target);
    write(&pair.source, "a.txt", "work\n");
    let arrival = carry_over(&pair, &rules());
    assert_eq!(
        before,
        fingerprint(&pair.target),
        "the person's checkout is as it was"
    );
    let branch = git(&arrival.worktree, &["branch", "--show-current"]);
    assert_eq!(branch, "soyeht/move/main/01234567");
    assert_eq!(
        git(&arrival.worktree, &["rev-parse", "HEAD"]),
        arrival.received.head
    );
}

#[test]
fn a_branch_with_commits_the_head_lacks_is_never_overwritten() {
    let pair = pair();
    git(&pair.target, &["checkout", "-q", "-b", "feat/own"]);
    write(&pair.target, "own.txt", "own\n");
    commit_all(&pair.target, "own commit");
    git(&pair.target, &["checkout", "-q", "main"]);
    git(&pair.source, &["checkout", "-q", "-b", "feat/own"]);
    write(&pair.source, "a.txt", "work\n");
    let own = git(&pair.target, &["rev-parse", "feat/own"]);
    let arrival = carry_over(&pair, &rules());
    assert_eq!(git(&pair.target, &["rev-parse", "feat/own"]), own);
    assert_eq!(
        git(&arrival.worktree, &["branch", "--show-current"]),
        "soyeht/move/feat/own/01234567"
    );
}

#[test]
fn moving_back_leaves_the_old_checkout_untouched() {
    let pair = pair();
    git(&pair.source, &["checkout", "-q", "-b", "feat/there"]);
    write(&pair.source, "a.txt", "work\n");
    write(&pair.source, "extra.txt", "extra\n");
    let there = carry_over(&pair, &rules());
    // More work on the other machine, then the way back: the source's old checkout still has
    // the branch checked out and the old changes in its files.
    write(&there.worktree, "a.txt", "more work\n");
    write(&there.worktree, "back.txt", "from there\n");
    let old_copy = fingerprint(&pair.source);
    let bundle = pair.lab.path("back.bundle");
    let request = CaptureRequest {
        folder: &there.worktree,
        move_id: "fedcba9876543210",
        bundle: &bundle,
    };
    let back = capture(&request, &rules()).unwrap();
    let received = receive(
        &pair.source,
        &rules(),
        "fedcba9876543210",
        &back.manifest(),
        back.bundle_bytes.map(|_| bundle.as_path()),
    )
    .unwrap();
    let plan = plan_branch(&pair.source, &rules(), &received).unwrap();
    assert_eq!(plan.kind, BranchKind::MoveBranch);
    assert_eq!(plan.name, "soyeht/move/feat/there/fedcba98");
    plan.create(&pair.source, &rules(), &received).unwrap();
    let arrival = pair.lab.path("back-arrival");
    git(
        &pair.source,
        &[
            "worktree",
            "add",
            "-q",
            arrival.to_str().unwrap(),
            &plan.name,
        ],
    );
    carry::apply(&arrival, &rules(), &received).unwrap();
    assert_eq!(
        old_copy,
        fingerprint(&pair.source),
        "the old checkout is byte for byte what it was"
    );
    assert_eq!(
        fs::read_to_string(arrival.join("back.txt")).unwrap(),
        "from there\n"
    );
    assert_eq!(status_of(&there.worktree), status_of(&arrival));
}

fn receive_bundle(
    pair: &Pair,
    captured: &carry::Capture,
    bundle: &Path,
) -> carry::Result<carry::Received> {
    receive(
        &pair.target,
        &rules(),
        MOVE_ID,
        &captured.manifest(),
        Some(bundle),
    )
}

/// The target receives a bundle and a manifest a sender wrote by hand: a head, and a work commit.
fn receive_written(
    pair: &Pair,
    head: String,
    work: String,
    bundle: &Path,
) -> carry::Result<carry::Received> {
    let manifest = Manifest {
        branch: "main".into(),
        head,
        staged: None,
        work: Some(work),
    };
    receive(&pair.target, &rules(), MOVE_ID, &manifest, Some(bundle))
}

fn manifest_of(captured: &carry::Capture) -> Manifest {
    captured.manifest()
}

#[test]
fn a_manifest_that_is_not_what_it_must_be_is_refused() {
    let pair = pair();
    let (captured, bundle) = captured(&pair);
    let good = manifest_of(&captured);
    let try_with = |id: &str, change: &dyn Fn(&mut Manifest)| {
        let mut manifest = good.clone();
        change(&mut manifest);
        receive(&pair.target, &rules(), id, &manifest, Some(&bundle))
    };
    for id in ["", "../escape", "a b", "x/y", "refs\n"] {
        assert_eq!(try_with(id, &|_| {}), Err(Error::ManifestInvalid), "{id:?}");
    }
    let invalid =
        |manifest: Manifest| receive(&pair.target, &rules(), MOVE_ID, &manifest, Some(&bundle));
    let head = &good.head;
    assert_eq!(
        invalid(Manifest {
            head: "HEAD".into(),
            ..good.clone()
        }),
        Err(Error::ManifestInvalid)
    );
    assert_eq!(
        invalid(Manifest {
            head: head.to_uppercase(),
            ..good.clone()
        }),
        Err(Error::ManifestInvalid)
    );
    assert_eq!(
        invalid(Manifest {
            branch: "a..b".into(),
            ..good.clone()
        }),
        Err(Error::ManifestInvalid)
    );
    assert_eq!(
        invalid(Manifest {
            branch: "bad name".into(),
            ..good.clone()
        }),
        Err(Error::ManifestInvalid)
    );
    assert_eq!(
        invalid(Manifest {
            work: None,
            ..good.clone()
        }),
        Err(Error::ManifestInvalid),
        "a staged commit with no work"
    );
    assert_eq!(
        receive(&pair.target, &rules(), MOVE_ID, &good, None),
        Err(Error::ManifestInvalid),
        "work with no bundle"
    );
    // A claim that is not in the bundle is not believed.
    let forged = Manifest {
        work: Some(head.clone()),
        ..good.clone()
    };
    assert_eq!(invalid(forged), Err(Error::BundleInvalid));
    assert!(git(&pair.target, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn a_bundle_may_carry_only_the_references_the_manifest_names() {
    let pair = pair();
    let (captured, _) = captured(&pair);
    let source = &pair.source;
    git(source, &["branch", "evil", "HEAD"]);
    let work = format!("refs/soyeht/move/{MOVE_ID}/work");
    let bundle = pair.lab.path("evil.bundle");
    git(
        source,
        &[
            "bundle",
            "create",
            "-q",
            bundle.to_str().unwrap(),
            "refs/heads/main",
            "refs/heads/evil",
            &work,
            "--not",
            "--remotes=origin",
        ],
    );
    let result = receive_bundle(&pair, &captured, &bundle);
    assert_eq!(result, Err(Error::BundleInvalid));
    let garbage = pair.lab.path("garbage.bundle");
    fs::write(&garbage, "not a bundle\n\nPACK").unwrap();
    let result = receive_bundle(&pair, &captured, &garbage);
    assert_eq!(result, Err(Error::BundleInvalid));
    assert!(git(&pair.target, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn a_bundle_that_builds_on_nothing_is_not_accepted_for_a_repository_that_is_here() {
    let pair = pair();
    let (captured, _) = captured(&pair);
    let work = format!("refs/soyeht/move/{MOVE_ID}/work");
    let staged = format!("refs/soyeht/move/{MOVE_ID}/staged");
    let full = pair.lab.path("full.bundle");
    git(
        &pair.source,
        &[
            "bundle",
            "create",
            "-q",
            full.to_str().unwrap(),
            "refs/heads/main",
            &work,
            &staged,
        ],
    );
    let result = receive_bundle(&pair, &captured, &full);
    assert_eq!(result, Err(Error::BuildsOnNothing));
}

#[test]
fn commits_the_target_cannot_get_are_a_missing_base() {
    let pair = pair();
    // A commit that only the source and origin have, and an origin the target cannot reach.
    write(&pair.source, "pushed.txt", "pushed\n");
    commit_all(&pair.source, "pushed");
    git(&pair.source, &["push", "-q", "origin", "main"]);
    let (captured, bundle) = captured(&pair);
    git(
        &pair.target,
        &[
            "remote",
            "set-url",
            "origin",
            pair.lab.path("gone.git").to_str().unwrap(),
        ],
    );
    let result = receive_bundle(&pair, &captured, &bundle);
    assert_eq!(result, Err(Error::BaseMissing));
    // With its own origin back, the target gets what the bundle left out.
    git(
        &pair.target,
        &["remote", "set-url", "origin", pair.origin.to_str().unwrap()],
    );
    let received = receive_bundle(&pair, &captured, &bundle).unwrap();
    assert_eq!(received.head, captured.head);
    let clean = fresh_head_only(&pair, &captured.head);
    assert_eq!(clean, Ok(()));
}

/// A head that is on origin needs no bundle; a target that lacks it gets it from its origin.
fn fresh_head_only(pair: &Pair, head: &str) -> Result<(), Error> {
    let manifest = Manifest {
        branch: "main".into(),
        head: head.to_owned(),
        staged: None,
        work: None,
    };
    receive(&pair.target, &rules(), "otherid", &manifest, None).map(|_| ())
}

#[test]
fn a_head_the_target_does_not_have_and_cannot_fetch_is_refused() {
    let pair = pair();
    let head = git(&pair.source, &["rev-parse", "HEAD"]);
    write(&pair.source, "x.txt", "x\n");
    commit_all(&pair.source, "unpushed");
    let unknown = git(&pair.source, &["rev-parse", "HEAD"]);
    let manifest = Manifest {
        branch: "main".into(),
        head: unknown,
        staged: None,
        work: None,
    };
    let result = receive(&pair.target, &rules(), MOVE_ID, &manifest, None);
    assert_eq!(result, Err(Error::BaseMissing));
    let known = Manifest {
        branch: "main".into(),
        head,
        staged: None,
        work: None,
    };
    assert!(receive(&pair.target, &rules(), MOVE_ID, &known, None).is_ok());
}

fn crafted(pair: &Pair, entries: &[(&'static str, Node)]) -> carry::Received {
    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let work = craft_commit(&pair.target, &head, entries);
    received_with(&head, &work)
}

fn unsafe_name(
    pair: &Pair,
    rules: &carry::Rules,
    entries: &[(&'static str, Node)],
) -> Option<String> {
    let received = crafted(pair, entries);
    match carry::check_paths(&pair.target, rules, &received) {
        Ok(()) => None,
        Err(Error::UnsafePath(name)) => Some(name),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_path_that_cannot_exist_safely_here_refuses_the_move() {
    let pair = pair();
    let rules = rules();
    let file = || Node::File("x\n");
    let cases: Vec<(&str, Vec<(&'static str, Node)>)> = vec![
        ("..", vec![("..", file())]),
        ("a/../b", vec![("a", Node::Dir(vec![("..", file())]))]),
        (
            "sub/.GIT/config",
            vec![(
                "sub",
                Node::Dir(vec![(".GIT", Node::Dir(vec![("config", file())]))]),
            )],
        ),
        (".git", vec![(".git", file())]),
        ("name.", vec![("name.", file())]),
        ("name ", vec![("name ", file())]),
        ("a\u{1}b", vec![("a\u{1}b", file())]),
        ("back\\slash", vec![("back\\slash", file())]),
        ("C:", vec![("C:", Node::Dir(vec![("x", file())]))]),
        (
            "x/link",
            vec![("x", Node::Dir(vec![("link", Node::Link("../../outside"))]))],
        ),
        ("abs", vec![("abs", Node::Link("/etc/passwd"))]),
        ("gl", vec![("gl", Node::Link("dir/.git/config"))]),
    ];
    for (expected, entries) in cases {
        let name = unsafe_name(&pair, &rules, &entries)
            .unwrap_or_else(|| panic!("{expected} was accepted"));
        assert!(
            name.starts_with(expected.split('/').next().unwrap()) || name == expected,
            "{name} for {expected}"
        );
    }
    let fine = vec![
        (
            "x",
            Node::Dir(vec![
                ("link", Node::Link("../a.txt")),
                ("same", Node::Link(".")),
            ]),
        ),
        ("a.txt", file()),
    ];
    assert_eq!(unsafe_name(&pair, &rules, &fine), None);
}

#[test]
fn names_that_differ_only_by_case_collide_where_case_is_folded() {
    let pair = pair();
    let mut folding = rules();
    folding.fold_case = Some(true);
    let two = vec![
        ("Readme.md", Node::File("1\n")),
        ("README.md", Node::File("2\n")),
    ];
    assert!(unsafe_name(&pair, &folding, &two).is_some());
    assert_eq!(
        unsafe_name(&pair, &rules(), &two),
        None,
        "a machine that keeps case holds both"
    );
    let folder = vec![
        ("A", Node::File("1\n")),
        ("a", Node::Dir(vec![("x", Node::File("2\n"))])),
    ];
    assert!(unsafe_name(&pair, &folding, &folder).is_some());
    let spaced = vec![
        ("Dir", Node::Dir(vec![("x", Node::File("1\n"))])),
        ("dir", Node::Dir(vec![("y", Node::File("2\n"))])),
    ];
    assert!(unsafe_name(&pair, &folding, &spaced).is_some());
    let same = vec![(
        "Dir",
        Node::Dir(vec![("x", Node::File("1\n")), ("y", Node::File("2\n"))]),
    )];
    assert_eq!(unsafe_name(&pair, &folding, &same), None);
    let mut asking = rules();
    asking.fold_case = None;
    assert_eq!(
        unsafe_name(&pair, &asking, &same),
        None,
        "the machine's own answer is used when none is given"
    );
}

#[test]
fn a_link_that_goes_through_a_link_of_the_tree_is_refused() {
    let pair = pair();
    let mut chain = String::new();
    for _ in 0..10 {
        chain.push_str("r/");
    }
    let target: &'static str =
        Box::leak(format!("{chain}../../../../../../../../../../etc/passwd").into_boxed_str());
    let entries = vec![("r", Node::Link(".")), ("l", Node::Link(target))];
    assert_eq!(unsafe_name(&pair, &rules(), &entries), Some("l".to_owned()));
    // The same where case is folded: the link is found by its folded name.
    let mut folding = rules();
    folding.fold_case = Some(true);
    let folded = vec![
        ("R", Node::Link(".")),
        ("l", Node::Link("r/../../etc/passwd")),
    ];
    assert_eq!(unsafe_name(&pair, &folding, &folded), Some("l".to_owned()));
    // A link whose last component is a link is that link's own entry, which is checked alone.
    let chained = vec![
        ("r", Node::Link("a.txt")),
        ("l", Node::Link("r")),
        ("a.txt", Node::File("x\n")),
    ];
    assert_eq!(unsafe_name(&pair, &rules(), &chained), None);
}

#[test]
fn the_head_is_checked_when_nothing_is_uncommitted() {
    let pair = pair();
    let base = git(&pair.target, &["rev-parse", "HEAD"]);
    let head = craft_commit(&pair.target, &base, &[("abs", Node::Link("/etc/passwd"))]);
    let received = carry::Received {
        move_id: MOVE_ID.to_owned(),
        branch: "main".to_owned(),
        head,
        staged: None,
        work: None,
    };
    assert_eq!(
        carry::check_paths(&pair.target, &rules(), &received),
        Err(Error::UnsafePath("abs".to_owned()))
    );
}

#[test]
fn names_that_differ_only_by_how_an_accent_is_written_collide_where_names_are_folded() {
    let pair = pair();
    let mut folding = rules();
    folding.fold_case = Some(true);
    let two = vec![
        ("caf\u{e9}", Node::File("1\n")),
        ("cafe\u{301}", Node::File("2\n")),
    ];
    assert!(unsafe_name(&pair, &folding, &two).is_some());
    assert_eq!(unsafe_name(&pair, &rules(), &two), None);
}

#[test]
fn a_bundle_over_the_limit_is_refused_before_it_is_read() {
    let pair = pair();
    let (captured, bundle) = captured(&pair);
    let mut small = rules();
    small.limits.git_bytes = 100;
    let result = receive(
        &pair.target,
        &small,
        MOVE_ID,
        &captured.manifest(),
        Some(&bundle),
    );
    assert!(
        matches!(
            result,
            Err(Error::Refused(carry::Refusal::TooLarge { limit: 100, .. }))
        ),
        "{result:?}"
    );
    assert!(git(&pair.target, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn a_move_refused_for_its_parents_keeps_no_reference() {
    let pair = pair();
    let base = git(&pair.source, &["rev-parse", "HEAD"]);
    write(&pair.source, "local.txt", "local\n");
    commit_all(&pair.source, "local");
    let head = git(&pair.source, &["rev-parse", "HEAD"]);
    // A work commit that is a child of something other than the head.
    let work = craft_commit(&pair.source, &base, &[("a.txt", Node::File("x\n"))]);
    let name = format!("refs/soyeht/move/{MOVE_ID}/work");
    git(&pair.source, &["update-ref", &name, &work]);
    let bundle = pair.lab.path("parents.bundle");
    git(
        &pair.source,
        &[
            "bundle",
            "create",
            "-q",
            bundle.to_str().unwrap(),
            "refs/heads/main",
            &name,
            "--not",
            "--remotes=origin",
        ],
    );
    let result = receive_written(&pair, head, work, &bundle);
    assert_eq!(result, Err(Error::ManifestInvalid));
    assert!(git(&pair.target, &["for-each-ref", "refs/soyeht"]).is_empty());
}

fn outside_of(worktree: &Path) -> Vec<String> {
    names_in(worktree.parent().unwrap())
}

#[test]
fn a_refused_move_writes_nothing() {
    let pair = pair();
    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let received = crafted(
        &pair,
        &[
            ("evil.txt", Node::File("x\n")),
            ("sub", Node::Dir(vec![("..", Node::File("y\n"))])),
        ],
    );
    let worktree = pair.lab.path("hostile-arrival");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            worktree.to_str().unwrap(),
            &head,
        ],
    );
    let before = (fingerprint(&worktree), outside_of(&worktree));
    let result = carry::apply(&worktree, &rules(), &received);
    assert!(matches!(result, Err(Error::UnsafePath(_))), "{result:?}");
    assert_eq!(before, (fingerprint(&worktree), outside_of(&worktree)));
    assert!(!worktree.join("evil.txt").exists());
}

#[test]
fn a_worktree_that_is_not_a_clean_checkout_of_the_head_is_refused() {
    let pair = pair();
    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let received = crafted(&pair, &[("a.txt", Node::File("work\n"))]);
    let worktree = pair.lab.path("dirty-arrival");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            worktree.to_str().unwrap(),
            &head,
        ],
    );
    write(&worktree, "stray.txt", "in the way\n");
    assert_eq!(
        carry::apply(&worktree, &rules(), &received),
        Err(Error::WorktreeNotClean)
    );
    fs::remove_file(worktree.join("stray.txt")).unwrap();
    write(&worktree, "a.txt", "edited\n");
    assert_eq!(
        carry::apply(&worktree, &rules(), &received),
        Err(Error::WorktreeNotClean)
    );
    git(&worktree, &["checkout", "--", "a.txt"]);
    let elsewhere = pair.lab.path("elsewhere");
    write(&pair.target, "n.txt", "n\n");
    commit_all(&pair.target, "another head");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            elsewhere.to_str().unwrap(),
            "HEAD",
        ],
    );
    assert_eq!(
        carry::apply(&elsewhere, &rules(), &received),
        Err(Error::WorktreeNotClean)
    );
    assert!(carry::apply(&worktree, &rules(), &received).is_ok());
    assert_eq!(
        fs::read_to_string(worktree.join("a.txt")).unwrap(),
        "work\n"
    );
}

#[test]
fn objects_that_git_itself_rejects_never_enter_the_repository() {
    let pair = pair();
    let head = git(&pair.source, &["rev-parse", "HEAD"]);
    let work = craft_commit(
        &pair.source,
        &head,
        &[("sub", Node::Dir(vec![("..", Node::File("y\n"))]))],
    );
    git(
        &pair.source,
        &[
            "update-ref",
            &format!("refs/soyeht/move/{MOVE_ID}/work"),
            &work,
        ],
    );
    let bundle = pair.lab.path("dotdot.bundle");
    git(
        &pair.source,
        &[
            "bundle",
            "create",
            "-q",
            bundle.to_str().unwrap(),
            &format!("refs/soyeht/move/{MOVE_ID}/work"),
            "--not",
            "--remotes=origin",
        ],
    );
    let result = receive_written(&pair, head, work, &bundle);
    assert!(result.is_err(), "{result:?}");
    assert!(git(&pair.target, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn the_branch_a_session_will_arrive_on_is_told_before_its_commits_are_here() {
    let pair = pair();
    let expect = |branch: &str, head: Option<&str>| {
        expect_branch(&pair.target, &rules(), MOVE_ID, branch, head).unwrap()
    };
    // No such branch: the same name, new.
    let plan = expect("feat/none", None);
    assert_eq!(
        (plan.name.as_str(), plan.kind),
        ("feat/none", BranchKind::New)
    );
    // A branch that is free is taken to advance when the head is not here to compare with.
    git(&pair.target, &["branch", "feat/free", "origin/main"]);
    let free = expect("feat/free", Some(&"a".repeat(40)));
    assert!(matches!(free.kind, BranchKind::Advance { .. }));
    // A branch that is checked out never moves: the arrival gets a branch of its own.
    let main = git(&pair.target, &["branch", "--show-current"]);
    let in_use = expect(&main, None);
    assert_eq!(in_use.kind, BranchKind::MoveBranch);
    assert!(in_use.name.starts_with(&format!("soyeht/move/{main}/")));
    // A move id that is not one is refused, as for the plan itself.
    assert!(matches!(
        expect_branch(&pair.target, &rules(), "../x", "feat/none", None),
        Err(Error::ManifestInvalid)
    ));
}

#[test]
fn a_plan_made_for_the_work_never_advances_a_branch_over_a_head_it_does_not_have() {
    let pair = pair();
    git(&pair.target, &["branch", "feat/own", "origin/main"]);
    // The head is not in this repository: nothing proves the branch is behind it.
    let received = carry::Received {
        move_id: MOVE_ID.into(),
        branch: "feat/own".into(),
        head: "a".repeat(40),
        staged: None,
        work: None,
    };
    let plan = plan_branch(&pair.target, &rules(), &received).unwrap();
    assert_eq!(plan.kind, BranchKind::MoveBranch);
    // A branch name or a head git would not take is refused before it reaches git.
    for (branch, head) in [
        ("-x", None),
        ("a..b", None),
        ("feat/own", Some("not-an-id")),
    ] {
        assert!(matches!(
            expect_branch(&pair.target, &rules(), MOVE_ID, branch, head),
            Err(Error::ManifestInvalid)
        ));
    }
}
