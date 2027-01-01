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

/// A fake `wt` that models `list`, `switch`, and `remove`, including a prunable or unprunable
/// missing worktree directory.
#[cfg(unix)]
fn lifecycle_adapter() -> (TestDirectory, CommandWorktree, PathBuf, PathBuf, PathBuf) {
    let (directory, executable, worktree) = wt_folder();
    let calls = directory.path().join("calls");
    let created = directory.path().join("created");
    let branch_only = directory.path().join("branch_only");
    let unprunable = directory.path().join("unprunable");
    let script = format!(
        "#!/bin/sh\n\
printf '%s\\n' \"$*\" >> '{calls}'\n\
case \" $* \" in\n\
  *\" list \"*)\n\
    if [ -e '{branch_only}' ]; then\n\
      printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\"}}]}}'\n\
    elif [ -e '{created}' ]; then\n\
      if [ -d '{tree}' ]; then\n\
        printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\",\
\"head\":{{\"sha\":\"abc\"}},\"worktree\":{{\"path\":\"{tree}\",\
\"changes\":{{\"staged\":false,\"modified\":false,\"untracked\":false,\
\"renamed\":false,\"deleted\":false}}}},\
\"default_branch\":{{\"integration\":{{\"reason\":\"ancestor\"}}}}}}]}}'\n\
      elif [ -e '{unprunable}' ]; then\n\
        printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\",\
\"head\":{{\"sha\":\"abc\"}},\"worktree\":{{\"path\":\"{tree}\",\"changes\":null}}}}]}}'\n\
      else\n\
        printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\",\
\"head\":{{\"sha\":\"abc\"}},\"worktree\":{{\"path\":\"{tree}\",\
\"prunable\":{{\"reason\":\"gitdir file points to non-existent location\"}},\
\"changes\":null}}}}]}}'\n\
      fi\n\
    else\n\
      printf '%s' '{{\"schema\":2,\"items\":[]}}'\n\
    fi ;;\n\
  *\" switch \"*)\n\
    mkdir -p '{tree}'; touch '{created}'; rm -f '{branch_only}'\n\
    printf '%s' '{{\"action\":\"created\",\"branch\":\"task/ws-9\",\"path\":\"{tree}\"}}' ;;\n\
  *\" remove \"*)\n\
    if [ -d '{tree}' ]; then\n\
      printf '%s' '{{\"kind\":\"worktree\",\"branch\":\"task/ws-9\",\
\"path\":\"{tree}\",\"branch_outcome\":\"not_attempted\"}}'\n\
    else\n\
      touch '{branch_only}'\n\
      printf '%s' '[{{\"branch\":\"task/ws-9\",\"branch_checked_out_at\":null,\
\"branch_outcome\":\"not_attempted\",\"kind\":\"branch_only\",\"pruned\":true}}]'\n\
    fi ;;\n\
esac\n",
        calls = calls.display(),
        branch_only = branch_only.display(),
        created = created.display(),
        tree = worktree.display(),
        unprunable = unprunable.display(),
    );
    let adapter = fake_adapter(&executable, &script);
    (directory, adapter, worktree, calls, unprunable)
}

#[cfg(unix)]
#[test]
fn command_adapter_uses_machine_output_and_never_deletes_the_branch() {
    let (directory, mut adapter, worktree, calls, _) = lifecycle_adapter();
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

#[cfg(unix)]
#[test]
fn deleted_prunable_worktree_is_pruned_and_recreated_on_prepare() {
    let (directory, mut adapter, worktree, calls, _) = lifecycle_adapter();
    let first = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    fs::remove_dir_all(&worktree).unwrap();
    fs::write(&calls, "").unwrap();

    let second = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    assert_eq!(second, first);
    assert!(worktree.is_dir());
    let log = fs::read_to_string(calls).unwrap();
    assert!(
        log.contains("remove --no-delete-branch --no-hooks --foreground --format=json task/ws-9")
    );
    assert!(log.contains("switch --no-cd --no-hooks --format=json task/ws-9"));
    assert!(!log.contains("--create"));
}

#[cfg(unix)]
#[test]
fn deleted_prunable_worktree_is_cleaned_even_through_a_symlinked_path() {
    let (directory, mut adapter, worktree, calls, _) = lifecycle_adapter();
    let prepared = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    let link_root = TestDirectory::new();
    let alias = link_root.path().join("alias");
    std::os::unix::fs::symlink(directory.path(), &alias).unwrap();
    let alias_tree = alias.join("tree");
    fs::remove_dir_all(&worktree).unwrap();
    fs::write(&calls, "").unwrap();

    let outcome = adapter
        .clean(directory.path(), &alias_tree, "task/ws-9")
        .unwrap();
    assert!(outcome.cleaned);
    assert_eq!(super::named(&alias_tree), PathBuf::from(&prepared.path));
    let log = fs::read_to_string(calls).unwrap();
    assert!(
        log.contains("remove --no-delete-branch --no-hooks --foreground --format=json task/ws-9")
    );
}

#[cfg(unix)]
#[test]
fn missing_folder_that_is_not_prunable_is_still_refused() {
    let (directory, mut adapter, worktree, calls, unprunable) = lifecycle_adapter();
    let prepared = adapter.prepare(directory.path(), "task/ws-9").unwrap();
    fs::remove_dir_all(&worktree).unwrap();
    fs::write(&unprunable, "").unwrap();
    fs::write(&calls, "").unwrap();

    assert!(adapter.prepare(directory.path(), "task/ws-9").is_err());
    let outcome = adapter
        .clean(directory.path(), Path::new(&prepared.path), "task/ws-9")
        .unwrap();
    assert!(!outcome.cleaned);
    assert_eq!(
        outcome.reason.as_deref(),
        Some("Worktree cleanliness is unknown")
    );
    let log = fs::read_to_string(calls).unwrap();
    assert!(!log.contains("remove"));
    assert!(!log.contains("switch"));
}

#[cfg(unix)]
#[test]
fn detached_head_worktree_is_refused_while_removed_folder_stays_cleaned() {
    let dir = TestDirectory::new();
    let repo = dir.path().join("repo");
    let wt_dir = dir.path().join("wt-task");
    fs::create_dir(&repo).unwrap();
    let run_git = |cwd: &Path, args: &[&str]| {
        let status = std::process::Command::new("git")
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    run_git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("a.txt"), "one\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "init"]);
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "task/ws-9",
            wt_dir.to_str().unwrap(),
        ],
    );
    run_git(&wt_dir, &["checkout", "-q", "--detach"]);

    let wt_bin = dir.path().join("fake-wt");
    let script = format!(
        "#!/bin/sh\n\
if [ -d '{wt}' ]; then\n\
  printf '%s' '{{\"schema\":2,\"items\":[\
{{\"branch\":null,\"worktree\":{{\"path\":\"{wt}\"}}}},\
{{\"branch\":\"task/ws-9\"}}]}}'\n\
else\n\
  printf '%s' '{{\"schema\":2,\"items\":[{{\"branch\":\"task/ws-9\"}}]}}'\n\
fi\n",
        wt = wt_dir.display()
    );
    let mut adapter = fake_adapter(&wt_bin, &script);

    // The same folder as the project's own is no worktree of the task.
    let own = adapter.clean(&wt_dir, &wt_dir, "task/ws-9").unwrap();
    assert!(own.cleaned);

    let outcome = adapter.clean(&repo, &wt_dir, "task/ws-9").unwrap();
    assert!(
        !outcome.cleaned,
        "detached worktree must not be reported cleaned"
    );
    assert!(outcome.reason.is_some());
    assert!(wt_dir.is_dir());

    run_git(
        &repo,
        &["worktree", "remove", "--force", wt_dir.to_str().unwrap()],
    );
    let gone = adapter.clean(&repo, &wt_dir, "task/ws-9").unwrap();
    assert!(gone.cleaned, "removed worktree stays cleaned");
    // A build that ran on may write its folder again; that is no checkout.
    fs::create_dir_all(wt_dir.join("target")).unwrap();
    let leftover = adapter.clean(&repo, &wt_dir, "task/ws-9").unwrap();
    assert!(
        leftover.cleaned,
        "a folder with no checkout holds nothing up"
    );
}

#[cfg(unix)]
#[test]
fn missing_branch_cleans_only_when_worktree_folder_is_gone() {
    let (directory, executable, worktree) = wt_folder();
    let mut adapter = fake_adapter(
        &executable,
        "#!/bin/sh\nprintf '%s' '{\"schema\":2,\"items\":[]}'\n",
    );

    let existing = adapter
        .clean(directory.path(), &worktree, "task/ws-9")
        .unwrap();
    assert!(!existing.cleaned);
    assert_eq!(
        existing.reason.as_deref(),
        Some("Task branch is not registered")
    );

    fs::write(worktree.join(".git"), "gitdir: elsewhere\n").unwrap();
    let linked = adapter
        .clean(directory.path(), &worktree, "task/ws-9")
        .unwrap();
    assert!(!linked.cleaned);
    assert!(
        linked
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("detached HEAD"))
    );

    fs::remove_dir_all(&worktree).unwrap();
    let gone = adapter
        .clean(directory.path(), &worktree, "task/ws-9")
        .unwrap();
    assert!(gone.cleaned);
    assert_eq!(gone.reason, None);
}

#[test]
fn validate_target_accepts_valid_git_branches_and_refuses_options_and_traversal() {
    let repository = std::env::temp_dir();
    let long = "a".repeat(200);
    for branch in [
        "task/ws-9",
        "release/1.2",
        "v2.0",
        "fix/config.yml",
        "feat/c++",
        "user@host/topic",
        "correção",
        long.as_str(),
    ] {
        assert!(
            super::validate_target(&repository, branch).is_ok(),
            "should accept {branch}"
        );
    }
    for branch in [
        "",
        "-b",
        "--force",
        "../escape",
        "a/../b",
        "/abs",
        "a\\b",
        "a/.hidden",
        "@",
        "a@{0}",
        "a b",
        "a;b",
        "$(a)",
        "a\nb",
        "a~1",
        "a:b",
        "a//b",
        "a/",
    ] {
        assert!(
            super::validate_target(&repository, branch).is_err(),
            "should refuse {branch}"
        );
    }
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

mod prompt_and_refusal_tests {
    use super::super::{super::clip::TRUNCATED, *};
    use serde_json::json;

    fn comment(n: usize, text: String) -> Comment {
        Comment {
            comment_id: format!("c{n}"),
            task_id: "WS-1".into(),
            author: "you".into(),
            text,
            at: "2026-09-11T00:00:00Z".into(),
        }
    }

    fn prompt_for(task: &Task, comments: &[Comment]) -> String {
        let request = DispatchRequest {
            repository: Path::new("/"),
            task,
            subitems: &[],
            comments,
            preset: TaskExecutor {
                workspace_default: true,
                harness: None,
                model: None,
                effort: None,
                permission_mode: None,
            },
            pane_id: "pane-1".into(),
        };
        let checkpoint = DispatchCheckpoint {
            stage: "pane_opened".into(),
            worktree_path: Some("/work/ws-1".into()),
            branch: Some("task/ws-1".into()),
            pane_id: Some("pane-1".into()),
        };
        first_prompt(&request, &checkpoint).unwrap()
    }

    #[test]
    fn the_instructions_name_both_calls_that_close_a_review() {
        let text = prompt_for(
            &crate::tasks::task_fixture(soyeht_protocol::TaskState::InProgress),
            &[],
        );
        for call in ["task_request_review", "task_complete"] {
            assert!(
                text.ends_with(INSTRUCTIONS) && INSTRUCTIONS.contains(call),
                "{call}"
            );
        }
    }

    #[test]
    fn a_small_task_keeps_every_section_and_every_comment() {
        let task = crate::tasks::task_fixture(soyeht_protocol::TaskState::InProgress);
        let text = prompt_for(
            &task,
            &[comment(2, "newer".into()), comment(1, "older".into())],
        );
        assert!(
            text.contains("## Comments\n- you: newer\n- you: older\n\n## Worktree\n/work/ws-1")
        );
        assert!(!text.contains("omitted"));
        assert!(text.ends_with(INSTRUCTIONS));
    }

    #[test]
    fn the_first_prompt_stays_within_the_limit_and_keeps_the_newest_comments() {
        let task = crate::tasks::task_fixture(soyeht_protocol::TaskState::InProgress);
        let comments: Vec<Comment> = (0..210)
            .rev()
            .map(|n| comment(n, format!("note {n} {}", "x".repeat(400))))
            .collect();
        let text = prompt_for(&task, &comments);
        assert!(text.len() <= limits::PROMPT_BYTES, "{}", text.len());
        assert!(text.contains("note 209 "), "the newest comment is kept");
        assert!(!text.contains("note 0 "), "the oldest comment is left out");
        let omitted = text
            .lines()
            .find_map(|line| {
                line.strip_prefix("- at least ")?
                    .strip_suffix(" earlier comments omitted")
            })
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(omitted > 0 && omitted < 210);
        assert_eq!(
            text.matches("- you: note ").count() + omitted,
            210,
            "every comment is either listed or counted"
        );
        assert!(text.contains("## Worktree\n/work/ws-1\n\nCreate subitems"));
    }

    #[test]
    fn the_omission_line_says_at_least_only_when_more_comments_exist_than_were_loaded() {
        let task = crate::tasks::task_fixture(soyeht_protocol::TaskState::InProgress);
        let comments = |count: usize| -> Vec<Comment> {
            (0..count)
                .rev()
                .map(|n| comment(n, format!("note {n} {}", "x".repeat(400))))
                .collect()
        };
        // The cap itself: every comment loaded, so the count of those left out is exact.
        let exact = prompt_for(&task, &comments(PROMPT_COMMENTS));
        assert!(exact.contains(" earlier comments omitted"));
        assert!(!exact.contains("at least"));
        // One more than the cap: there are older comments that were not even loaded.
        let more = prompt_for(&task, &comments(PROMPT_COMMENTS + 1));
        assert!(more.contains("- at least "));
        assert!(more.len() <= limits::PROMPT_BYTES);
        // Few enough comments to list every one: no line at all.
        assert!(!prompt_for(&task, &comments(3)).contains("omitted"));
    }

    #[test]
    fn oversized_fields_are_cut_on_a_character_boundary_with_a_marker() {
        let mut task = crate::tasks::task_fixture(soyeht_protocol::TaskState::InProgress);
        let wide = "\u{20ac}".repeat(limits::PROMPT_BYTES);
        task.title.clone_from(&wide);
        task.description.clone_from(&wide);
        task.must_not_change.clone_from(&wide);
        task.how_to_verify = Some(wide.clone());
        let huge = [comment(1, wide.clone()), comment(0, wide)];
        let text = prompt_for(&task, &huge);
        assert!(text.len() <= limits::PROMPT_BYTES, "{}", text.len());
        assert!(text.contains(TRUNCATED));
        assert!(text.ends_with(INSTRUCTIONS));
    }

    #[test]
    fn cleanup_refuses_dirty_and_unreachable_worktrees_before_removal() {
        let path = "/tmp/task-ws-9";
        let dirty = json!({"schema":2,"items":[{
            "branch":"task/ws-9","head":{"sha":"abc"},
            "worktree":{"path":path,"changes":{"staged":false,"modified":true,
                "untracked":false,"renamed":false,"deleted":false}},
            "default_branch":{"integration":{"reason":"ancestor"}}
        }]});
        assert_eq!(
            cleanup_refusal(&dirty, "task/ws-9").unwrap().as_deref(),
            Some("Worktree has uncommitted changes")
        );
        let unreachable = json!({"schema":2,"items":[{
            "branch":"task/ws-9","head":{"sha":"abc"},
            "worktree":{"path":path,"changes":{"staged":false,"modified":false,
                "untracked":false,"renamed":false,"deleted":false}}
        }]});
        assert_eq!(
            cleanup_refusal(&unreachable, "task/ws-9")
                .unwrap()
                .as_deref(),
            Some("Worktree HEAD is not reachable from a branch outside the worktree")
        );
    }
}
