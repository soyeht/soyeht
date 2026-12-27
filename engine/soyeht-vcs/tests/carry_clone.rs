//! The clone a target makes of the project a move needs (contract 26, slice M11), with real git.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_platform::git::Probe;
use soyeht_vcs::carry::{self, Error};
use std::{fs, path::PathBuf, time::Duration};

fn limits() -> soyeht_process::Limits {
    soyeht_process::Limits::new(Duration::from_secs(60), 64 * 1024 * 1024)
}

/// A clone of an origin that is not there, into `name`.
fn failing_clone(lab: &Pair, name: &str) -> carry::Result<PathBuf> {
    let none = lab.lab.path("no-such-origin");
    carry::clone(
        none.to_str().unwrap(),
        &lab.lab.root,
        name,
        "file",
        Probe::system,
        limits(),
    )
}

fn clone_of(lab: &Pair, name: &str, protocols: &str) -> carry::Result<PathBuf> {
    let origin = lab.origin.to_str().unwrap();
    carry::clone(
        origin,
        &lab.lab.root,
        name,
        protocols,
        Probe::system,
        limits(),
    )
}

#[test]
fn the_project_is_cloned_with_its_files_its_origin_and_no_hook_from_any_template() {
    let pair = pair();
    let folder = clone_of(&pair, "project", "file").unwrap();
    assert_eq!(folder, pair.lab.path("project"));
    // Git for Windows checks files out with its own line ends.
    let text = fs::read_to_string(folder.join("a.txt")).unwrap();
    assert_eq!(text.replace("\r\n", "\n"), "one\ntwo\nthree\n");
    assert_eq!(
        git(&folder, &["remote", "get-url", "origin"]),
        pair.origin.to_str().unwrap()
    );
    assert_eq!(git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    // The template of git's own installation holds sample hooks; the clone took none.
    assert!(!folder.join(".git/hooks").join("pre-commit.sample").exists());
}

#[test]
fn only_the_protocols_the_caller_names_are_spoken() {
    let pair = pair();
    // The origin is a path, which git speaks as `file`: with only `https` allowed it is refused.
    assert!(clone_of(&pair, "refused", "https:ssh").is_err());
    assert!(!pair.lab.path("refused").exists());
}

#[test]
fn a_clone_that_fails_leaves_no_folder_and_an_address_or_name_that_is_not_plain_never_starts() {
    let pair = pair();
    assert!(failing_clone(&pair, "gone").is_err());
    assert!(!pair.lab.path("gone").exists());
    for name in ["", ".", "..", "a/b", "../escape", "/abs"] {
        let result = clone_of(&pair, name, "file");
        assert_eq!(result, Err(Error::ManifestInvalid), "{name:?}");
    }
    let dash = carry::clone(
        "--upload-pack=x",
        &pair.lab.root,
        "dash",
        "file",
        Probe::system,
        limits(),
    );
    assert_eq!(dash, Err(Error::ManifestInvalid));
    // A folder that is there is never written into, and never removed.
    fs::create_dir_all(pair.lab.path("taken")).unwrap();
    fs::write(pair.lab.path("taken").join("mine.txt"), "mine").unwrap();
    assert!(clone_of(&pair, "taken", "file").is_err());
    assert!(pair.lab.path("taken").join("mine.txt").exists());
}
