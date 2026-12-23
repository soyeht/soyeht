//! A carried `.gitattributes` chooses the filter a file goes to, and a carried `.lfsconfig` names
//! the server Git LFS asks for it. The checkout on the target must run no filter, whoever
//! configured it, leave pointers as they are, and say what it left. The filters below write a mark
//! whenever they are started at all.
//!
//! One test, because it sets the process's environment.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, LfsLeft, Received};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\noid sha256:\
    4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";

/// A machine-wide configuration with two drivers, one of them Git LFS's name. Each program of
/// theirs appends its name to `marks`.
fn machine_config(lab: &Lab, marks: &Path) -> std::path::PathBuf {
    let mut config = String::new();
    for (driver, programs) in [
        ("lfs", &["smudge", "clean", "process"][..]),
        ("mine", &["smudge", "clean"][..]),
    ] {
        config.push_str(&format!("[filter \"{driver}\"]\n\trequired = true\n"));
        for program in programs {
            let script = lab.path(&format!("{driver}-{program}.sh"));
            fs::write(
                &script,
                format!(
                    "#!/bin/sh\necho {driver}-{program} >> '{}'\ncat\n",
                    marks.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            config.push_str(&format!("\t{program} = {}\n", script.display()));
        }
    }
    let file = lab.path("machine-gitconfig");
    fs::write(&file, config).unwrap();
    file
}

/// `.lfsconfig` is taken from the worktree, else the index, else `HEAD`, with what it includes; a
/// link is not followed to be shown, and a file that cannot be read leaves the pointers told.
fn server_is_read_where_git_lfs_reads_it(arrival: &Path) {
    let told = |rules: &carry::Rules| {
        carry::pointers_left(arrival, rules)
            .unwrap()
            .expect("pointers are told")
            .server
    };
    let server = || told(&rules());
    let shown = Some("files.example.invalid:8443".to_owned());
    let file = arrival.join(".lfsconfig");
    git(arrival, &["add", ".lfsconfig"]);
    fs::remove_file(&file).unwrap();
    assert_eq!(server(), shown, "from the index");
    git(arrival, &["commit", "-q", "-m", "project"]);
    git(arrival, &["rm", "-q", "--cached", ".lfsconfig"]);
    assert_eq!(server(), shown, "from HEAD");
    std::os::unix::fs::symlink("a.txt", &file).unwrap();
    assert_eq!(server(), None, "a link");
    fs::remove_file(&file).unwrap();
    fs::write(
        arrival.join("more"),
        "[lfs]\n\turl = https://included.example.invalid/\n",
    )
    .unwrap();
    fs::write(&file, "[include]\n\tpath = more\n").unwrap();
    assert_eq!(server(), Some("included.example.invalid".to_owned()));
    let long = format!("[lfs]\n\turl = https://{}/\n", "a".repeat(64 * 1024));
    fs::write(&file, long).unwrap();
    let mut small = rules();
    small.limits.command.stdout_bytes = 32 * 1024;
    assert_eq!(told(&small), None, "an address over the output limit");
}

#[test]
fn the_checkout_on_the_target_runs_no_filter_and_says_what_it_left() {
    let pair = pair();
    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let work = craft_commit(
        &pair.target,
        &head,
        &[
            (
                ".gitattributes",
                Node::File("*.bin filter=lfs\n*.dat filter=mine\n"),
            ),
            (
                ".lfsconfig",
                Node::File("[lfs]\n\turl = https://token@files.example.invalid:8443/store\n"),
            ),
            ("a.dat", Node::File("data\n")),
            ("x.bin", Node::File(POINTER)),
            ("a.txt", Node::File("one\ntwo\nthree\n")),
        ],
    );
    let received = Received {
        move_id: MOVE_ID.to_owned(),
        branch: "main".to_owned(),
        head: head.clone(),
        staged: None,
        work: Some(work.clone()),
    };
    let worktree = |name: &str| {
        let folder = pair.lab.path(name);
        git(
            &pair.target,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                folder.to_str().unwrap(),
                &head,
            ],
        );
        folder
    };
    let control = worktree("control");
    let arrival = worktree("arrival");

    let marks = pair.lab.path("marks");
    let machine = machine_config(&pair.lab, &marks);
    // SAFETY: this file holds one test, so no other thread reads or writes the environment.
    unsafe {
        std::env::set_var("GIT_CONFIG_SYSTEM", &machine);
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::remove_var("GIT_CONFIG_NOSYSTEM");
    }

    // The control: the same checkout with no care starts them. Its result does not matter (the
    // stand-in does not speak the protocol of a `process` filter).
    Command::new("git")
        .current_dir(&control)
        .args(["read-tree", "-m", "-u", &head, &work])
        .output()
        .unwrap();
    let started = fs::read_to_string(&marks).unwrap_or_default();
    assert!(
        started.contains("mine-smudge") && started.contains("lfs-process"),
        "the control starts the filters: {started}"
    );
    fs::remove_file(&marks).unwrap();

    carry::apply(&arrival, &rules(), &received).unwrap();
    let left = carry::pointers_left(&arrival, &rules()).unwrap();
    let started = fs::read_to_string(&marks).unwrap_or_default();
    assert!(started.is_empty(), "the move started: {started}");
    assert_eq!(fs::read_to_string(arrival.join("x.bin")).unwrap(), POINTER);
    assert_eq!(fs::read_to_string(arrival.join("a.dat")).unwrap(), "data\n");
    assert_eq!(
        left,
        Some(LfsLeft {
            server: Some("files.example.invalid:8443".to_owned()),
        })
    );
    server_is_read_where_git_lfs_reads_it(&arrival);
    // No pointer, nothing to say.
    fs::write(arrival.join("x.bin"), "the file itself\n").unwrap();
    assert_eq!(carry::pointers_left(&arrival, &rules()).unwrap(), None);
}
