//! The clone a target makes of the project a move needs (contract 26, slice M11), with real git.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, Error};
use std::{fs, path::PathBuf, time::Duration};

fn limits() -> soyeht_process::Limits {
    soyeht_process::Limits::new(Duration::from_secs(60), 64 * 1024 * 1024)
}

fn clone_of(lab: &Pair, name: &str, protocols: &str) -> carry::Result<PathBuf> {
    let origin = lab.origin.to_str().unwrap();
    carry::clone(origin, &lab.lab.root, name, protocols, limits())
}

#[test]
fn the_project_is_cloned_with_its_files_its_origin_and_no_hook_from_any_template() {
    let pair = pair();
    let folder = clone_of(&pair, "project", "file").unwrap();
    assert_eq!(folder, pair.lab.path("project"));
    assert_eq!(
        fs::read_to_string(folder.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(
        git(&folder, &["remote", "get-url", "origin"]),
        pair.origin.to_str().unwrap()
    );
    assert_eq!(git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    // The template of git's own installation holds sample hooks; the clone took none.
    assert!(!folder.join(".git/hooks").join("pre-commit.sample").exists());
}

#[test]
fn a_clone_that_fails_leaves_no_folder_and_an_address_or_name_that_is_not_plain_never_starts() {
    let pair = pair();
    let none = pair.lab.path("no-such-origin");
    let failed = carry::clone(
        none.to_str().unwrap(),
        &pair.lab.root,
        "gone",
        "file",
        limits(),
    );
    assert!(failed.is_err());
    assert!(!pair.lab.path("gone").exists());
    for name in ["", ".", "..", "a/b", "../escape", "/abs"] {
        let result = clone_of(&pair, name, "file");
        assert_eq!(result, Err(Error::ManifestInvalid), "{name:?}");
    }
    let dash = carry::clone("--upload-pack=x", &pair.lab.root, "dash", "file", limits());
    assert_eq!(dash, Err(Error::ManifestInvalid));
    // A folder that holds something is never written into.
    fs::create_dir_all(pair.lab.path("taken")).unwrap();
    fs::write(pair.lab.path("taken").join("mine.txt"), "mine").unwrap();
    assert!(clone_of(&pair, "taken", "file").is_err());
    assert!(pair.lab.path("taken").join("mine.txt").exists());
}

#[test]
fn an_empty_folder_the_caller_reserved_is_filled_and_one_that_fails_is_removed() {
    let pair = pair();
    fs::create_dir_all(pair.lab.path("reserved")).unwrap();
    let folder = clone_of(&pair, "reserved", "file").unwrap();
    assert!(folder.join(".git").exists());
    fs::create_dir_all(pair.lab.path("reserved-failing")).unwrap();
    let none = pair.lab.path("no-such-origin");
    let failed = carry::clone(
        none.to_str().unwrap(),
        &pair.lab.root,
        "reserved-failing",
        "file",
        limits(),
    );
    assert!(failed.is_err());
    assert!(!pair.lab.path("reserved-failing").exists());
}

#[test]
fn only_the_protocols_the_caller_names_are_spoken() {
    let pair = pair();
    // The origin is a path, which git speaks as `file`: with only `https` allowed it is refused.
    assert!(clone_of(&pair, "refused", "https:ssh").is_err());
    assert!(!pair.lab.path("refused").exists());
}
