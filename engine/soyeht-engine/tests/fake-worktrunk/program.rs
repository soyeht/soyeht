//! A stand-in for the `wt` worktree command, driven by the engine integration tests. It keeps
//! worktrees as folders under `<repository>/.test-worktrees` and answers with the same JSON the
//! real command prints. Invoked as `wt <flag> <repository> <command> ... <branch>`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
    time::Duration,
};

const BRANCH_FILE: &str = ".soyeht-test-branch";
const WORKTREES: &str = ".test-worktrees";

/// What git prints for `arguments` in `folder`, when it succeeds: a worktree the stand-in made
/// of a real repository (a move's arrival) is read from git, not from a marker file.
fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The path a real worktree is reported by: as the system names it, which is how the command
/// prints the worktree of a repository.
///
/// A test asks for another spelling of the same folder with a file: `linked` goes through a link
/// and `dotted` through a `..`, which a client that does not resolve paths takes for other folders.
fn shown(repository: &Path, path: &Path) -> PathBuf {
    let spelling = fs::read_to_string(marker(repository, "test-wt-spelling")).unwrap_or_default();
    let name = path.file_name().unwrap();
    match spelling.trim() {
        "linked" => {
            let link = marker(repository, "test-wt-link");
            if !link.exists() {
                soyeht_platform::fs::symlink(repository.join(WORKTREES), &link).unwrap();
            }
            link.join(name)
        }
        "dotted" => repository
            .join(WORKTREES)
            .join("..")
            .join(WORKTREES)
            .join(name),
        _ if is_checkout(path) => {
            soyeht_platform::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
        }
        _ => path.to_owned(),
    }
}

fn is_checkout(path: &Path) -> bool {
    path.join(".git").exists()
}

fn list(repository: &Path) {
    let mut paths: Vec<PathBuf> = fs::read_dir(repository.join(WORKTREES))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    paths.sort();
    let items: Vec<_> = paths
        .iter()
        .map(|path| {
            let checkout = is_checkout(path);
            let branch = if checkout {
                git(path, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default()
            } else {
                fs::read_to_string(path.join(BRANCH_FILE)).unwrap_or_default()
            };
            let changed = if checkout {
                git(path, &["status", "--porcelain"]).is_some_and(|status| !status.is_empty())
            } else {
                path.join(".dirty").exists()
            };
            let mut item = json!({
                "branch": branch,
                "head": {"sha": "abc"},
                "worktree": {
                    "path": shown(repository, path),
                    "changes": {
                        "staged": false,
                        "modified": changed,
                        "untracked": false,
                        "renamed": false,
                        "deleted": false,
                    },
                },
            });
            if !path.join(".unreachable").exists() {
                item["default_branch"] = json!({"integration": {"reason": "ancestor"}});
            }
            item
        })
        .collect();
    println!("{}", json!({"schema": 2, "items": items}));
}

/// A file of the test's, in the repository's own git folder so that it never shows as a change.
fn marker(repository: &Path, name: &str) -> PathBuf {
    repository.join(".git").join(name)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (Some(repository), Some(command)) = (arguments.get(1), arguments.get(2)) else {
        return ExitCode::from(2);
    };
    let repository = Path::new(repository);
    // Every command is written down, so a test sees what the engine asked.
    if let Ok(mut calls) = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(marker(repository, "test-wt-calls"))
    {
        writeln!(calls, "{command}").unwrap();
    }
    // The commands the test made to fail, named in a file.
    let failing = fs::read_to_string(marker(repository, "test-wt-fail")).unwrap_or_default();
    if failing.lines().any(|name| name == command) {
        eprintln!("wt {command}: failed on purpose");
        return ExitCode::from(1);
    }
    if command == "list" {
        list(repository);
        return ExitCode::SUCCESS;
    }
    let branch = arguments.last().cloned().unwrap_or_default();
    let path = repository.join(WORKTREES).join(branch.replace('/', "-"));
    match command.as_str() {
        "switch" => {
            let known = format!("refs/heads/{branch}");
            if git(repository, &["rev-parse", "--verify", "-q", &known]).is_some() {
                // A branch the repository has: a real worktree on it, as the command makes.
                if !is_checkout(&path) {
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    let at = path.to_string_lossy().into_owned();
                    git(repository, &["worktree", "add", &at, &branch]).unwrap();
                }
            } else {
                fs::create_dir_all(&path).unwrap();
                fs::write(path.join(BRANCH_FILE), &branch).unwrap();
            }
            // The worktree is made; the answer takes as long as the test says.
            if let Some(millis) = fs::read_to_string(marker(repository, "test-wt-delay-ms"))
                .ok()
                .and_then(|text| text.trim().parse().ok())
            {
                fs::write(marker(repository, "test-wt-made"), "").unwrap();
                thread::sleep(Duration::from_millis(millis));
            }
            println!(
                "{}",
                json!({"path": shown(repository, &path), "branch": branch})
            );
        }
        "remove" => {
            let reported = shown(repository, &path);
            if is_checkout(&path) {
                let at = path.to_string_lossy().into_owned();
                git(repository, &["worktree", "remove", "--force", &at]);
            }
            let _ = fs::remove_dir_all(&path);
            println!(
                "{}",
                json!({"kind": "worktree", "branch": branch, "path": reported,
                    "branch_outcome": "not_attempted"})
            );
        }
        _ => return ExitCode::from(2),
    }
    ExitCode::SUCCESS
}
