//! The adapter that runs `wt`: which program it starts, where it finds it, what it asks of it
//! and what the git `wt` starts is told.

use super::{CommandWorktree, WorktreePort};

#[test]
fn the_engine_runs_the_programs_name_on_this_system() {
    let port = CommandWorktree::default();
    assert_eq!(port.executable, soyeht_platform::worktrunk::PROGRAM);
    assert!(
        !cfg!(windows) || port.executable != "wt",
        "that is Windows Terminal"
    );
}

// The tests that need a directory write a shell script as the fake program, so the directory
// helper exists on Unix only, as those tests do.
#[cfg(unix)]
use super::LIST_TIMEOUT;
#[cfg(unix)]
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(unix)]
struct TestDirectory(PathBuf);

#[cfg(unix)]
impl TestDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sn-worktree-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(unix)]
impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn command_adapter_uses_machine_output_and_never_deletes_the_branch() {
    let directory = TestDirectory::new();
    let executable = directory.path().join("fake-wt");
    let worktree = directory.path().join("task-tree");
    let calls = directory.path().join("calls");
    let state = directory.path().join("created");
    fs::create_dir(&worktree).unwrap();
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \" $* \" in\n  *\" list \"*) if [ -e '{}' ]; then printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\",\"head\":{{\"sha\":\"abc\"}},\"worktree\":{{\"path\":\"{}\",\"changes\":{{\"staged\":false,\"modified\":false,\"untracked\":false,\"renamed\":false,\"deleted\":false}}}},\"default_branch\":{{\"integration\":{{\"reason\":\"ancestor\"}}}}}}]}}'; else printf '%s' '{{\"schema\":2,\"items\":[]}}'; fi ;;\n  *\" switch \"*) touch '{}'; printf '%s' '{{\"action\":\"created\",\"branch\":\"task/ws-9\",\"path\":\"{}\"}}' ;;\n  *\" remove \"*) printf '%s' '{{\"kind\":\"worktree\",\"branch\":\"task/ws-9\",\"path\":\"{}\",\"branch_outcome\":\"not_attempted\"}}' ;;\nesac\n",
        calls.display(),
        state.display(),
        worktree.display(),
        state.display(),
        worktree.display(),
        worktree.display(),
    );
    fs::write(&executable, script).unwrap();
    let mut permissions = fs::metadata(&executable).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&executable, permissions).unwrap();
    let mut adapter = CommandWorktree::using(executable.to_string_lossy().into());
    let prepared = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    assert_eq!(prepared.path, worktree.to_string_lossy());
    assert!(
        adapter
            .clean(directory.path(), &worktree, "task/ws-9")
            .unwrap()
            .cleaned
    );
    let calls = fs::read_to_string(calls).unwrap();
    assert!(calls.contains("switch --no-cd --no-hooks --format=json --create task/ws-9"));
    assert!(
        calls.contains("remove --no-delete-branch --no-hooks --foreground --format=json task/ws-9")
    );
}

/// An engine started at login has the user manager's `PATH`, which lacks the folder a login
/// shell adds. `wt` is found on the launch `PATH` alone (ADR 0135).
#[cfg(unix)]
#[test]
fn wt_is_found_on_the_launch_path_when_the_process_path_lacks_it() {
    let folder = TestDirectory::new();
    let wt = folder.path().join("wt");
    fs::write(&wt, "#!/bin/sh\necho '{\"schema\":2,\"items\":[]}'\n").unwrap();
    let mut permissions = fs::metadata(&wt).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&wt, permissions).unwrap();
    let process_path = std::env::var_os("PATH").unwrap_or_default();
    assert!(
        !std::env::split_paths(&process_path).any(|entry| entry == folder.path()),
        "the process PATH does not name the folder"
    );
    let adapter = CommandWorktree::using(soyeht_platform::worktrunk::PROGRAM.into());
    let repository = TestDirectory::new();
    // A folder that holds git and nothing else, so the only thing a search path can lack is
    // `wt`: git is on both paths below, and only one of them has the fake `wt`.
    let git = std::env::split_paths(&process_path)
        .map(|directory| directory.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap();
    let git_only = TestDirectory::new();
    std::os::unix::fs::symlink(&git, git_only.path().join("git")).unwrap();
    let without = std::env::join_paths([git_only.path()]).unwrap();
    let with = std::env::join_paths([folder.path(), git_only.path()]).unwrap();
    let probe = soyeht_platform::git::Probe {
        path: without.clone(),
        ..soyeht_platform::git::Probe::system()
    };
    soyeht_process::require_git_with(&probe).expect("git is found on the path without `wt`");
    let found = adapter.wt_on(&with, repository.path(), &["list"], LIST_TIMEOUT);
    assert!(found.unwrap().status.success());
    // The git check before it passed (above), so it is `wt` that cannot start.
    let missing = adapter.wt_on(&without, repository.path(), &["list"], LIST_TIMEOUT);
    assert!(
        missing.is_err(),
        "no `wt` on a path that has git and not the folder"
    );
}

/// A move's arrival checks out commits another machine sent, whose `.lfsconfig` can name a Git LFS
/// server: the git that `wt` starts for it is told to leave the pointers as they are. A task's
/// worktree is the person's own branch and gets its large files as always.
#[cfg(unix)]
#[test]
fn only_a_received_branch_is_checked_out_without_downloading_large_files() {
    let directory = TestDirectory::new();
    let executable = directory.path().join("fake-wt");
    let worktree = directory.path().join("tree");
    let seen = directory.path().join("seen");
    fs::create_dir(&worktree).unwrap();
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n  *\" switch \"*) printf '%s\\n' \"${{GIT_LFS_SKIP_SMUDGE-unset}}\" >> '{}'; printf '%s' '{{\"branch\":\"moved\",\"path\":\"{}\"}}' ;;\n  *) printf '%s' '{{\"schema\":2,\"items\":[]}}' ;;\nesac\n",
        seen.display(),
        worktree.display(),
    );
    fs::write(&executable, script).unwrap();
    let mut permissions = fs::metadata(&executable).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&executable, permissions).unwrap();
    let mut adapter = CommandWorktree::using(executable.to_string_lossy().into());
    adapter.prepare_received(directory.path(), "moved").unwrap();
    adapter.prepare(directory.path(), "moved").unwrap();
    let inherited = std::env::var("GIT_LFS_SKIP_SMUDGE").unwrap_or_else(|_| "unset".into());
    assert_eq!(
        fs::read_to_string(seen).unwrap(),
        format!("1\n{inherited}\n")
    );
}
