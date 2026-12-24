//! The end of a move's references: they go once the move is older than the limit, and nothing
//! else of the repository changes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry;
use std::{path::Path, time::Duration};

const KEPT: Duration = Duration::from_secs(30 * 86400);

fn references(repository: &Path) -> Vec<String> {
    git(
        repository,
        &["for-each-ref", "--format=%(refname)", "refs/soyeht"],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

fn point(repository: &Path, name: &str, days: u64) {
    let commit = commit_made_ago(repository, days);
    git(repository, &["update-ref", name, &commit]);
}

#[test]
fn an_old_move_goes_and_a_young_one_stays() {
    let pair = pair();
    let source = &pair.source;
    let head = git(source, &["rev-parse", "refs/heads/main"]);
    point(source, "refs/soyeht/move/old/staged", 31);
    point(source, "refs/soyeht/move/old/work", 31);
    point(source, "refs/soyeht/moved/old", 31);
    point(source, "refs/soyeht/move/young/work", 29);
    point(source, "refs/soyeht/moved/young", 29);
    assert_eq!(carry::expire(source, &rules(), KEPT, &[]).unwrap(), 3);
    assert_eq!(
        references(source),
        ["refs/soyeht/move/young/work", "refs/soyeht/moved/young"]
    );
    assert_eq!(git(source, &["rev-parse", "refs/heads/main"]), head);
}

/// A target pins the head the source's branch had, which may be an old commit.
#[test]
fn a_move_is_dated_by_its_newest_commit_and_the_branch_is_never_touched() {
    let pair = pair();
    let target = &pair.target;
    let old = commit_made_ago(target, 100);
    git(target, &["update-ref", "refs/heads/main", &old]);
    git(
        target,
        &["update-ref", "refs/soyeht/move/working/head", &old],
    );
    point(target, "refs/soyeht/move/working/work", 1);
    git(target, &["update-ref", "refs/soyeht/move/clean/head", &old]);
    // Deleted through, this one would take the branch it names with it.
    git(
        target,
        &[
            "symbolic-ref",
            "refs/soyeht/move/link/head",
            "refs/heads/main",
        ],
    );
    assert_eq!(carry::expire(target, &rules(), KEPT, &[]).unwrap(), 2);
    assert_eq!(
        references(target),
        [
            "refs/soyeht/move/working/head",
            "refs/soyeht/move/working/work"
        ]
    );
    assert_eq!(git(target, &["rev-parse", "refs/heads/main"]), old);
}

#[test]
fn a_move_that_still_reads_its_references_keeps_them() {
    let pair = pair();
    point(&pair.source, "refs/soyeht/move/open/work", 31);
    let keep = ["open".to_owned()];
    assert_eq!(
        carry::expire(&pair.source, &rules(), KEPT, &keep).unwrap(),
        0
    );
    assert_eq!(references(&pair.source), ["refs/soyeht/move/open/work"]);
}

#[test]
fn the_references_of_a_captured_move_are_dated_by_its_capture() {
    let pair = pair();
    write(&pair.source, "a.txt", "changed\n");
    let arrival = carry_over(&pair, &rules());
    assert!(arrival.capture.confirm(&pair.source, &rules()).unwrap());
    assert_eq!(carry::expire(&pair.source, &rules(), KEPT, &[]).unwrap(), 0);
    std::thread::sleep(Duration::from_millis(1100));
    let removed = carry::expire(&pair.source, &rules(), Duration::ZERO, &[]).unwrap();
    assert_eq!(removed, 2, "the work, and the note");
    assert!(references(&pair.source).is_empty());
}
