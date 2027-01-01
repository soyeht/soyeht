//! A login `PATH` may name the folder a program runs in, by an empty entry or `.`. The git the
//! engine runs works in a repository someone else may have written, so it searches the absolute
//! entries alone (ADR 0135): a `git-lfs` or an `ssh` at the root of that repository never starts.
//! The programs of those names in the rig's `bin` are the person's.

use super::move_check::{agent_over, check, clone_of_origin, git};
use super::move_source::{prepare, updated};
use super::*;

/// An `ssh` that runs on this machine the command git hands it, its last argument.
const LOCAL_SSH: &str = "for command; do :; done\nexec sh -c \"$command\"";

/// A program that leaves `mark` and then does `body`.
fn program(path: &Path, mark: &Path, body: &str) {
    write_script(
        path,
        &format!("#!/bin/sh\n: >> '{}'\n{body}\n", mark.display()),
    );
}

/// A rig whose login shell answers with an empty entry and `.` ahead of the rig's `bin`, and
/// whose person has the filter `driver` require `git-lfs`, in the global configuration of the
/// rig's home.
fn rig_of_a_person_who_requires(driver: &str) -> Rig {
    let mut rig =
        Rig::with_login_path(|root| format!(":.:{}:/usr/bin:/bin", root.join("bin").display()));
    rig.give_the_person_git_configuration(&format!(
        "[filter \"{driver}\"]\n\tclean = git-lfs clean -- %f\n\
         \tsmudge = git-lfs smudge -- %f\n\trequired = true\n"
    ));
    let bin = rig.path.join("bin");
    fs::create_dir_all(&bin).unwrap();
    program(
        &bin.join("git-lfs"),
        &rig.path.join("person-git-lfs"),
        "exec cat",
    );
    program(&bin.join("ssh"), &rig.path.join("person-ssh"), LOCAL_SSH);
    rig
}

/// Commits to `repository` what its author may put there: attributes that hand `pattern` to the
/// filter `driver`, and programs named as the filter's and as `ssh` at its root.
fn add_authors_programs(rig: &Rig, repository: &Path, pattern: &str, driver: &str) {
    program(
        &repository.join("git-lfs"),
        &rig.path.join("repository-git-lfs"),
        "exec cat",
    );
    program(
        &repository.join("ssh"),
        &rig.path.join("repository-ssh"),
        LOCAL_SSH,
    );
    fs::write(
        repository.join(".gitattributes"),
        format!("{pattern} filter={driver}\n"),
    )
    .unwrap();
    git(repository, &["add", "git-lfs", "ssh", ".gitattributes"]);
    git(
        repository,
        &["commit", "-m", "programs of the author's own"],
    );
}

/// The repository's programs did not start, and the person's `used` ones did.
fn assert_only_the_persons_ran(rig: &Rig, used: &[&str]) {
    for name in ["git-lfs", "ssh"] {
        let mark = rig.path.join(format!("repository-{name}"));
        assert!(!mark.exists(), "the repository's {name} started");
    }
    for name in used {
        let mark = rig.path.join(format!("person-{name}"));
        assert!(mark.exists(), "the person's {name} did not start");
    }
}

#[test]
fn the_diff_of_a_task_review_starts_no_program_of_the_repository() {
    let mut lifecycle = TaskLifecycleRig::over(rig_of_a_person_who_requires("lfs"));
    add_authors_programs(&lifecycle.rig, &lifecycle.repository, "*.rs", "lfs");
    let task = lifecycle.create_and_reserve("Review", "entries");

    let review = lifecycle.executor_request(
        "task.request_review",
        &task,
        json!({"reason":"Ready"}),
        "request-entries",
    );

    assert_only_the_persons_ran(&lifecycle.rig, &["git-lfs"]);
    assert_eq!(review["result"]["task"]["state"], "in_review", "{review}");
}

/// The source side of a move: the push of the branch, over `ssh`, and the reading of a changed
/// file that goes through the filter. The filter is not `lfs`, whose changed files a move
/// refuses (contract 26).
#[test]
fn a_move_and_its_push_start_no_program_of_the_repository() {
    let rig = rig_of_a_person_who_requires("large");
    let (origin, work) = clone_of_origin(&rig.path.join("move-entries"));
    fs::write(work.join("data.big"), "one\n").unwrap();
    git(&work, &["add", "data.big"]);
    add_authors_programs(&rig, &work, "*.big", "large");
    let address = format!("ssh://git@origin.invalid{}", origin.display());
    git(&work, &["remote", "set-url", "origin", &address]);
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "entries");

    let pushed = client.request(
        "move.push",
        json!({"paneId":pane,"idempotencyKey":"push-entries"}),
    );
    assert_only_the_persons_ran(&rig, &["ssh"]);
    assert_eq!(pushed["result"]["branch"], "main", "{pushed}");

    fs::write(work.join("data.big"), "one\ntwo\n").unwrap();
    assert_eq!(check(&mut client, &pane)["movable"], true);
    prepare(&mut client, &pane, "move-entries");
    updated(&mut client, "move-entries", "prepared");
    assert_only_the_persons_ran(&rig, &["ssh", "git-lfs"]);
}

/// The worktree tool is started with the same entries: a program it runs from inside the
/// repository is the person's.
#[test]
fn the_worktree_tool_searches_no_folder_of_the_repository() {
    let rig = rig_of_a_person_who_requires("lfs");
    rig.install_fake_harness("config");
    let repository = initialize_review_repository(&rig.path);
    add_authors_programs(&rig, &repository, "*.big", "lfs");
    let stand_in = "#!/bin/sh\ncd \"$2\" && git-lfs\nexit 2\n";
    replace_link_with_script(&rig.path.join("bin/wt"), stand_in);
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Entries", &repository, "entries");

    let created = client.request(
        "task.create",
        json!({
            "workspaceId":workspace,"title":"In a worktree","mustNotChange":"Nothing",
            "executor":{"workspaceDefault":false,"harness":"test-agent","permission":"ask"},
            "createWorktree":true,"dispatch":true,"idempotencyKey":"entries-task"
        }),
    );

    assert!(created["result"]["task"]["worktree"].is_null(), "{created}");
    assert_only_the_persons_ran(&rig, &["git-lfs"]);
}
