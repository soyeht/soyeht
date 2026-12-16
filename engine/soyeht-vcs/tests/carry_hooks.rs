//! No program the repository names runs: not a hook, not a filter, not the file monitor, not a
//! signing program. The traps below are real scripts that leave a mark when they start, and the
//! control proves that they do start when git is run without the move's care.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const HOOKS: [&str; 11] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-checkout",
    "post-merge",
    "post-rewrite",
    "post-index-change",
    "reference-transaction",
    "pre-auto-gc",
    "pre-push",
];

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn mark(markers: &Path, name: &str) -> String {
    format!("echo ran >> '{}/{name}'", markers.display())
}

/// Hooks in the repository's folder and in a folder `core.hooksPath` names, a filter on every
/// file with all three of its programs, the file monitor and a signing program.
fn set_traps(repo: &Path, markers: &Path, process: bool, hooks_path: bool) {
    let tools = repo.join(".git/traps");
    fs::create_dir_all(&tools).unwrap();
    let elsewhere = repo.join(".git/other-hooks");
    fs::create_dir_all(&elsewhere).unwrap();
    for hook in HOOKS {
        script(
            &repo.join(".git/hooks").join(hook),
            &mark(markers, &format!("hook-{hook}")),
        );
        script(
            &elsewhere.join(hook),
            &mark(markers, &format!("path-{hook}")),
        );
    }
    for (name, body) in [
        ("clean", format!("{}; cat", mark(markers, "filter-clean"))),
        ("smudge", format!("{}; cat", mark(markers, "filter-smudge"))),
        ("process", mark(markers, "filter-process")),
        ("monitor", mark(markers, "fsmonitor")),
        ("sign", mark(markers, "signing")),
    ] {
        script(&tools.join(name), &body);
    }
    fs::write(repo.join(".git/info/attributes"), "* filter=probe\n").unwrap();
    let tool = |name: &str| tools.join(name).display().to_string();
    let mut settings = vec![
        ("filter.probe.clean", tool("clean")),
        ("filter.probe.smudge", tool("smudge")),
        ("filter.probe.required", "true".to_owned()),
        ("core.fsmonitor", tool("monitor")),
        ("gpg.program", tool("sign")),
        ("commit.gpgsign", "true".to_owned()),
    ];
    if process {
        settings.push(("filter.probe.process", tool("process")));
    }
    if hooks_path {
        settings.push(("core.hooksPath", elsewhere.display().to_string()));
    }
    for (key, value) in settings {
        let status = Command::new("git")
            .current_dir(repo)
            .args(["config", key, &value])
            .status()
            .unwrap();
        assert!(status.success());
    }
}

fn marks(markers: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(markers)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Runs git on a clone with the traps set, with no care, and returns the marks it left.
fn marks_of(
    pair: &Pair,
    name: &str,
    process: bool,
    hooks_path: bool,
    arguments: &[&[&str]],
) -> Vec<String> {
    let markers = pair.lab.path(&format!("markers-{name}"));
    fs::create_dir_all(&markers).unwrap();
    let control = pair.lab.path(name);
    git(
        &pair.lab.root,
        &[
            "clone",
            "-q",
            pair.origin.to_str().unwrap(),
            control.to_str().unwrap(),
        ],
    );
    set_traps(&control, &markers, process, hooks_path);
    write(&control, "a.txt", "changed\n");
    for step in arguments {
        Command::new("git")
            .current_dir(&control)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "x")
            .env("GIT_AUTHOR_EMAIL", "x@example.invalid")
            .env("GIT_COMMITTER_NAME", "x")
            .env("GIT_COMMITTER_EMAIL", "x@example.invalid")
            .args(*step)
            .output()
            .unwrap();
    }
    marks(&markers)
}

#[test]
fn the_traps_start_when_git_is_run_with_no_care() {
    let pair = pair();
    let steps: [&[&str]; 3] = [&["status"], &["add", "-A"], &["commit", "-m", "x"]];
    let process = marks_of(&pair, "control-process", true, false, &steps);
    assert!(
        process.contains(&"filter-process".to_owned()),
        "{process:?}"
    );
    assert!(process.contains(&"fsmonitor".to_owned()), "{process:?}");
    let in_folder = marks_of(&pair, "control-hooks", false, false, &steps);
    for expected in ["filter-clean", "hook-pre-commit", "signing"] {
        assert!(
            in_folder.contains(&expected.to_owned()),
            "{expected} in {in_folder:?}"
        );
    }
    let elsewhere = marks_of(&pair, "control-path", false, true, &steps);
    assert!(
        elsewhere.contains(&"path-pre-commit".to_owned()),
        "{elsewhere:?}"
    );
}

#[test]
fn no_hook_filter_monitor_or_signing_program_runs_during_a_move() {
    let pair = pair();
    let markers = pair.lab.path("markers");
    fs::create_dir_all(&markers).unwrap();
    for repo in [&pair.source, &pair.target] {
        set_traps(repo, &markers, true, true);
    }
    let rules = rules();
    write(&pair.source, "a.txt", "staged\n");
    git(&pair.source, &["add", "a.txt"]);
    write(&pair.source, "a.txt", "work\n");
    write(&pair.source, "new.txt", "new\n");
    write(&pair.source, "dir/b.txt", "bee changed\n");
    assert!(
        markers_are_empty(&markers),
        "set-up must not leave marks: {:?}",
        marks(&markers)
    );

    carry::inspect(&pair.source, &rules).unwrap();
    let arrival = carry_over(&pair, &rules);
    assert!(arrival.capture.unchanged(&pair.source, &rules).unwrap());
    assert!(arrival.capture.confirm(&pair.source, &rules).unwrap());
    carry::expire(&pair.source, &rules, std::time::Duration::from_secs(3600)).unwrap();
    assert!(arrival.worktree.join("new.txt").exists());
    assert_eq!(
        marks(&markers),
        Vec::<String>::new(),
        "a program of the repository ran"
    );
}

fn markers_are_empty(markers: &Path) -> bool {
    marks(markers).is_empty()
}
