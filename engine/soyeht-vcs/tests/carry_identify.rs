//! Which repository a folder is in: the target's question of which workspaces hold a project.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::identify;
use std::fs;

#[test]
fn a_folder_of_a_clone_is_known_by_its_root_and_its_origin() {
    let lab = Lab::new();
    let pair = pair();
    let nested = pair.source.join("deep/er");
    fs::create_dir_all(&nested).unwrap();
    let found = identify(&nested, &rules()).unwrap().unwrap();
    assert_eq!(
        found.root,
        soyeht_platform::fs::canonicalize(&pair.source).unwrap()
    );
    assert!(found.origin.is_some());
    drop(lab);
}

#[test]
fn a_repository_with_no_origin_has_none_and_a_plain_folder_is_not_one() {
    let lab = Lab::new();
    let folder = lab.path("alone");
    fs::create_dir_all(&folder).unwrap();
    assert_eq!(identify(&folder, &rules()).unwrap(), None);
    git(&folder, &["init", "-q", "-b", "main"]);
    let found = identify(&folder, &rules()).unwrap().unwrap();
    assert_eq!(found.origin, None);
}
