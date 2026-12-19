//! A capture made before an engine restarted is found again from the references it kept, and
//! judges the folder as the capture itself would.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::Capture;

fn restored(pair: &Pair, made: &Capture) -> Capture {
    Capture::restore(&pair.source, MOVE_ID, &made.branch, &made.head, &rules()).unwrap()
}

#[test]
fn a_restored_capture_names_what_the_capture_made_and_judges_the_folder_alike() {
    let pair = pair();
    write(&pair.source, "a.txt", "one\nTWO\nthree\n");
    write(&pair.source, "new.txt", "new\n");
    git(&pair.source, &["add", "a.txt"]);
    write(&pair.source, "a.txt", "one\nTWO\nTHREE\n");
    let made = capture_now(&pair);
    let again = restored(&pair, &made);
    assert_eq!(again.manifest(), made.manifest());
    assert_eq!(again.subfolder, made.subfolder);
    assert!(again.unchanged(&pair.source, &rules()).unwrap());
    write(&pair.source, "new.txt", "changed\n");
    assert!(!again.unchanged(&pair.source, &rules()).unwrap());
    assert!(!made.unchanged(&pair.source, &rules()).unwrap());
}

#[test]
fn a_clean_folder_restores_to_the_head_and_a_folder_that_moved_on_is_changed() {
    let pair = pair();
    let made = capture_now(&pair);
    assert!(made.work.is_none());
    let again = restored(&pair, &made);
    assert!(again.work.is_none() && again.staged.is_none());
    assert!(again.unchanged(&pair.source, &rules()).unwrap());
    write(&pair.source, "extra.txt", "x\n");
    commit_all(&pair.source, "later");
    assert!(!again.unchanged(&pair.source, &rules()).unwrap());
}

#[test]
fn a_move_that_left_no_references_is_not_restored_with_a_head_it_did_not_have() {
    let pair = pair();
    assert!(Capture::restore(&pair.source, MOVE_ID, "main", "nothex", &rules()).is_err());
}
