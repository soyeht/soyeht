//! A move brings pointers, not large files, and runs none of the target's filters for it
//! (contract 26, section 5.2): the carried `.gitattributes` would choose which one. The target's
//! engine runs with a machine-wide git configuration that names two drivers, and each records the
//! git command that started it.

use super::move_arrival::{PLAIN, Pair, pair_in};
use super::move_check::git;
use super::*;
use std::{os::unix::fs::PermissionsExt, process::Command};

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\noid sha256:\
    4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";

/// The drivers of the target's machine: every program appends the command line of the git that
/// started it to `filter-starts`.
fn machine_config(rig: &Rig) -> Vec<(String, String)> {
    let starts = rig.path.join("filter-starts");
    let script = rig.path.join("filter.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nps -o args= -p $PPID >> '{}'\ncat\n",
            starts.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let file = rig.path.join("machine-gitconfig");
    let script = script.display();
    fs::write(
        &file,
        format!(
            "[filter \"lfs\"]\n\tsmudge = {script}\n\tprocess = {script}\n\
             [filter \"mine\"]\n\tsmudge = {script}\n"
        ),
    )
    .unwrap();
    vec![("GIT_CONFIG_SYSTEM".to_owned(), file.display().to_string())]
}

/// The source's repository gets files its attributes hand to filters, on the remote, and the
/// target's clone fetches them without checking them out.
fn large_files(pair: &Pair) {
    let work = &pair.work;
    for (name, content) in [
        (".gitattributes", "*.bin filter=lfs\n*.dat filter=mine\n"),
        (
            ".lfsconfig",
            "[lfs]\n\turl = https://token@files.example.invalid/store\n",
        ),
        ("big.bin", POINTER),
        ("other.dat", "data\n"),
    ] {
        fs::write(work.join(name), content).unwrap();
    }
    let off = ["-c", "filter.lfs.process=", "-c", "filter.lfs.clean="];
    let mut add = off.to_vec();
    add.extend([
        "add",
        ".gitattributes",
        ".lfsconfig",
        "big.bin",
        "other.dat",
    ]);
    git(work, &add);
    git(work, &["commit", "-m", "large files"]);
    git(work, &["push", "origin", "HEAD:main"]);
    git(&pair.clone, &["fetch", "origin"]);
}

/// The first of `starts` that a command writing files made.
fn writing_start(starts: &str) -> Option<&str> {
    let writers = [
        "worktree",
        "reset",
        "read-tree",
        "checkout",
        "checkout-index",
    ];
    starts
        .lines()
        .find(|line| line.split_whitespace().any(|word| writers.contains(&word)))
}

/// A checkout that takes no care, in the target's environment, starts the drivers and says which
/// git did: without this, the check below could pass on drivers that never record.
fn control(pair: &Pair) {
    let starts = pair.source.path.join("filter-starts");
    let folder = pair.target.path.join("control");
    // Its result does not matter: the stand-in does not speak a `process` filter's protocol.
    Command::new("git")
        .arg("-C")
        .arg(&pair.clone)
        .env(
            "GIT_CONFIG_SYSTEM",
            pair.source.path.join("machine-gitconfig"),
        )
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_CONFIG_NOSYSTEM")
        .args(["worktree", "add", "--detach"])
        .arg(&folder)
        .arg("origin/main")
        .output()
        .unwrap();
    let recorded = fs::read_to_string(&starts).unwrap_or_default();
    assert!(
        writing_start(&recorded).is_some(),
        "the control records no filter: {recorded}"
    );
    git(
        &pair.clone,
        &["worktree", "remove", "--force", folder.to_str().unwrap()],
    );
    fs::remove_file(starts).unwrap();
}

#[test]
fn an_arrival_runs_no_filter_of_the_target_and_says_it_holds_pointers() {
    let mut pair = pair_in("arrival-lfs", &PLAIN, &PLAIN, machine_config);
    large_files(&pair);
    control(&pair);
    pair.carry("arrive-lfs");
    let arrived = pair.materialize("arrive-lfs", true);

    let warning = arrived["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["kind"] == "lfs_pointers")
        .unwrap_or_else(|| panic!("no lfs_pointers in {arrived}"));
    assert_eq!(warning["subject"], "files.example.invalid");
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    let worktree = PathBuf::from(pair.to.pane(&pane)["cwd"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(worktree.join("big.bin")).unwrap(),
        POINTER
    );
    assert_eq!(
        fs::read_to_string(worktree.join("other.dat")).unwrap(),
        "data\n"
    );
    // A git that only reads may start a filter later, on the person's own say; none of the
    // commands that wrote the files did.
    let starts = fs::read_to_string(pair.source.path.join("filter-starts")).unwrap_or_default();
    assert_eq!(writing_start(&starts), None, "{starts}");
}
