//! The end of a move's references: those of the moves the caller names go, and nothing else of
//! the repository changes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry;
use std::path::Path;

fn references(repository: &Path) -> Vec<String> {
    git(
        repository,
        &["for-each-ref", "--format=%(refname)", "refs/soyeht"],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

#[test]
fn only_the_references_of_the_named_moves_go() {
    let pair = pair();
    let source = &pair.source;
    let head = git(source, &["rev-parse", "refs/heads/main"]);
    for name in [
        "refs/soyeht/move/named/head",
        "refs/soyeht/move/named/work",
        "refs/soyeht/moved/named",
        "refs/soyeht/move/named-too/work",
        "refs/soyeht/move/other/work",
        "refs/soyeht/moved/other",
    ] {
        git(source, &["update-ref", name, "HEAD"]);
    }
    let moves = ["named".to_owned()].into();
    assert_eq!(
        carry::delete_references(source, &rules(), &moves).unwrap(),
        3
    );
    assert_eq!(
        references(source),
        [
            "refs/soyeht/move/named-too/work",
            "refs/soyeht/move/other/work",
            "refs/soyeht/moved/other"
        ]
    );
    assert_eq!(git(source, &["rev-parse", "refs/heads/main"]), head);
}

/// Deleted through, a symbolic reference would take the branch it names with it.
#[test]
fn a_symbolic_reference_goes_and_the_branch_it_names_stays() {
    let pair = pair();
    let target = &pair.target;
    let head = git(target, &["rev-parse", "refs/heads/main"]);
    git(
        target,
        &[
            "symbolic-ref",
            "refs/soyeht/move/link/head",
            "refs/heads/main",
        ],
    );
    let moves = ["link".to_owned()].into();
    assert_eq!(
        carry::delete_references(target, &rules(), &moves).unwrap(),
        1
    );
    assert!(references(target).is_empty());
    assert_eq!(git(target, &["rev-parse", "refs/heads/main"]), head);
}
