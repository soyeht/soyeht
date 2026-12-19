//! The push of the branch a move offers the person (contract 26, slice M14), with real git.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, Error, Refusal};

#[test]
fn the_branch_reaches_origin_by_the_same_name_and_the_work_stays_where_it_is() {
    let pair = pair();
    git(&pair.source, &["switch", "-q", "-c", "feature"]);
    write(&pair.source, "a.txt", "one\ntwo\nthree\nfour\n");
    commit_all(&pair.source, "more");
    write(&pair.source, "uncommitted.txt", "mine\n");
    let pushed = carry::push(&pair.source, &rules()).unwrap();
    assert_eq!(pushed.branch, "feature");
    assert_eq!(pushed.head, git(&pair.source, &["rev-parse", "HEAD"]));
    assert_eq!(
        git(&pair.origin, &["rev-parse", "refs/heads/feature"]),
        pushed.head
    );
    // Only the commits go: the file nobody committed is still there and nowhere else.
    assert!(pair.source.join("uncommitted.txt").exists());
    assert!(!git_ok(
        &pair.origin,
        &["cat-file", "-e", "refs/heads/feature:uncommitted.txt"]
    ));
}

#[test]
fn a_branch_origin_has_moved_elsewhere_is_refused_and_never_forced() {
    let pair = pair();
    write(&pair.target, "a.txt", "theirs\n");
    commit_all(&pair.target, "theirs");
    git(&pair.target, &["push", "-q", "origin", "main"]);
    let theirs = git(&pair.origin, &["rev-parse", "main"]);
    write(&pair.source, "a.txt", "mine\n");
    commit_all(&pair.source, "mine");
    assert!(matches!(
        carry::push(&pair.source, &rules()),
        Err(Error::Command(_))
    ));
    assert_eq!(git(&pair.origin, &["rev-parse", "main"]), theirs);
}

#[test]
fn what_there_is_nothing_to_push_to_is_refused_before_git_pushes() {
    let pair = pair();
    git(&pair.source, &["checkout", "-q", "--detach"]);
    assert!(matches!(
        carry::push(&pair.source, &rules()),
        Err(Error::Refused(Refusal::DetachedHead))
    ));
    git(&pair.source, &["checkout", "-q", "main"]);
    git(&pair.source, &["remote", "remove", "origin"]);
    assert!(matches!(
        carry::push(&pair.source, &rules()),
        Err(Error::Refused(Refusal::NoOrigin))
    ));
    assert!(matches!(
        carry::push(&pair.lab.path("nowhere"), &rules()),
        Err(Error::Refused(Refusal::NoRepository))
    ));
}
