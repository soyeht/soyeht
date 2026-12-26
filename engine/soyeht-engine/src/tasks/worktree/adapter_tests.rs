//! The adapter that runs `wt`: which program it starts, where it finds it, what it asks of it
//! and what the git `wt` starts is told.

use super::CommandWorktree;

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
use super::{LIST_TIMEOUT, WorktreePort};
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
        // ignored: a temporary folder left behind fails nothing.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A folder for a fake `wt`, with where the program goes and the worktree it answers with.
#[cfg(unix)]
fn wt_folder() -> (TestDirectory, PathBuf, PathBuf) {
    let directory = TestDirectory::new();
    let executable = directory.path().join("fake-wt");
    let worktree = directory.path().join("tree");
    fs::create_dir(&worktree).unwrap();
    (directory, executable, worktree)
}

#[cfg(unix)]
fn fake_program(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(path, mode).unwrap();
}

/// The adapter over a fake `wt` that runs `script`.
#[cfg(unix)]
fn fake_adapter(executable: &Path, script: &str) -> CommandWorktree {
    fake_program(executable, script);
    CommandWorktree::using(executable.to_string_lossy().into())
}

#[cfg(unix)]
#[test]
fn command_adapter_uses_machine_output_and_never_deletes_the_branch() {
    let (directory, executable, worktree) = wt_folder();
    let calls = directory.path().join("calls");
    let state = directory.path().join("created");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \" $* \" in\n  *\" list \"*) if [ -e '{}' ]; then printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\",\"head\":{{\"sha\":\"abc\"}},\"worktree\":{{\"path\":\"{}\",\"changes\":{{\"staged\":false,\"modified\":false,\"untracked\":false,\"renamed\":false,\"deleted\":false}}}},\"default_branch\":{{\"integration\":{{\"reason\":\"ancestor\"}}}}}}]}}'; else printf '%s' '{{\"schema\":2,\"items\":[]}}'; fi ;;\n  *\" switch \"*) touch '{}'; printf '%s' '{{\"action\":\"created\",\"branch\":\"task/ws-9\",\"path\":\"{}\"}}' ;;\n  *\" remove \"*) printf '%s' '{{\"kind\":\"worktree\",\"branch\":\"task/ws-9\",\"path\":\"{}\",\"branch_outcome\":\"not_attempted\"}}' ;;\nesac\n",
        calls.display(),
        state.display(),
        worktree.display(),
        state.display(),
        worktree.display(),
        worktree.display(),
    );
    let mut adapter = fake_adapter(&executable, &script);
    let prepared = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    let canonical = soyeht_platform::fs::canonicalize(&worktree).unwrap();
    assert_eq!(prepared.path, canonical.to_string_lossy());
    assert!(
        adapter
            .clean(directory.path(), &canonical, "task/ws-9")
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
    fake_program(&wt, "#!/bin/sh\necho '{\"schema\":2,\"items\":[]}'\n");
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
    let list = |path: &std::ffi::OsStr| {
        adapter.wt_on(
            soyeht_process::ReadOnlyGit::prepare_with,
            path,
            repository.path(),
            &["list"],
            LIST_TIMEOUT,
        )
    };
    let found = list(&with);
    assert!(found.unwrap().status.success());
    // The git check before it passed (above), so it is `wt` that cannot start.
    let missing = list(&without);
    assert!(
        missing.is_err(),
        "no `wt` on a path that has git and not the folder"
    );
}

/// A move's arrival checks out commits another machine sent, whose `.gitattributes` chooses the
/// filter a file goes to and whose `.lfsconfig` can name a server: the git that `wt` starts for it
/// is told to run no filter and to download nothing. A task's worktree is the person's own branch
/// and gets its large files as always.
#[cfg(unix)]
#[test]
fn only_a_received_branch_is_checked_out_with_every_filter_off() {
    let (directory, executable, worktree) = wt_folder();
    let seen = directory.path().join("seen");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n  *\" switch \"*) env | grep -E '^GIT_(CONFIG|LFS)' > '{}'; printf '%s' '{{\"branch\":\"moved\",\"path\":\"{}\"}}' ;;\n  *) printf '%s' '{{\"schema\":2,\"items\":[]}}' ;;\nesac\n",
        seen.display(),
        worktree.display(),
    );
    let mut adapter = fake_adapter(&executable, &script);
    // What the git that the last `switch` could start was told, as `key=value`.
    let told = || {
        let environment = fs::read_to_string(&seen).unwrap();
        let variables: std::collections::HashMap<&str, &str> = environment
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        let settings: Vec<String> = (0..)
            .map_while(|number| {
                let key = variables.get(format!("GIT_CONFIG_KEY_{number}").as_str())?;
                let value = variables.get(format!("GIT_CONFIG_VALUE_{number}").as_str())?;
                Some(format!("{key}={value}"))
            })
            .collect();
        let skips = variables.get("GIT_LFS_SKIP_SMUDGE").unwrap_or(&"unset");
        (settings, (*skips).to_owned())
    };

    adapter.prepare_received(directory.path(), "moved").unwrap();
    let (settings, skips) = told();
    for setting in [
        "filter.lfs.smudge=",
        "filter.lfs.process=",
        "filter.lfs.required=false",
        "submodule.recurse=false",
    ] {
        assert!(settings.iter().any(|told| told == setting), "{settings:?}");
    }
    assert_eq!(skips, "1");

    adapter.prepare(directory.path(), "moved").unwrap();
    let (settings, skips) = told();
    assert!(
        !settings.iter().any(|told| told.starts_with("filter.lfs.")),
        "{settings:?}"
    );
    let inherited = std::env::var("GIT_LFS_SKIP_SMUDGE").unwrap_or_else(|_| "unset".into());
    assert_eq!(skips, inherited);
}

#[cfg(unix)]
#[test]
fn lsof_warnings_without_a_process_do_not_refuse_while_errors_and_pids_still_do() {
    use std::os::unix::process::ExitStatusExt;
    let output = |code: i32, stdout: &[u8], stderr: &[u8]| soyeht_process::Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    };
    let warning = b"lsof: WARNING: can't stat() fuse file system /run/user/1000/gvfs\n      Output information may be incomplete.\n";
    assert!(!super::lsof_uses(&output(1, b"", warning)).unwrap());
    assert!(super::lsof_uses(&output(0, b"p12345\n", warning)).unwrap());
    assert!(
        super::lsof_uses(&output(1, b"", b"lsof: status error on /missing: ENOENT\n")).is_err()
    );
    assert!(super::lsof_uses(&output(2, b"", warning)).is_err());
}

#[test]
fn rename_probe_restores_an_unused_folder_and_recognizes_in_use_errors() {
    let root = std::env::temp_dir().join(format!("sn-probe-{}", uuid::Uuid::new_v4()));
    let worktree = root.join("tree");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(worktree.join("marker.txt"), "ok").unwrap();

    assert!(!super::rename_probe_in_use(&worktree).unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("marker.txt")).unwrap(),
        "ok"
    );
    assert!(super::is_in_use_error(&std::io::Error::from(
        std::io::ErrorKind::PermissionDenied
    )));
    assert!(super::is_in_use_error(&std::io::Error::from_raw_os_error(
        32
    )));
    assert!(!super::is_in_use_error(&std::io::Error::from(
        std::io::ErrorKind::NotFound
    )));

    // ignored: temporary test directory cleanup
    let _ = std::fs::remove_dir_all(&root);
}
