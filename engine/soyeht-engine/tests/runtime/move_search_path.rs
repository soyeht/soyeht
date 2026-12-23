//! The git the engine runs on the person's behalf finds itself, and the programs it starts, on
//! the `PATH` of the person's login shell (ADR 0135), not on the engine's own: a filter driver
//! such as Git LFS is wherever the person installed it. The folder `login-only` of these rigs is
//! named by the login shell alone.

use super::move_check::{agent_over, check, clone_of_origin, git};
use super::move_source::{prepare, updated};
use super::*;

/// The login-only folder's program `name`, a script.
fn install_login_only(rig: &Rig, name: &str, script: &str) {
    let folder = rig.path.join("login-only");
    fs::create_dir_all(&folder).unwrap();
    write_script(&folder.join(name), script);
}

/// A move of a folder whose changed file goes through a filter that the person's global git
/// configuration requires, as Git LFS's setup does, with its program on the login `PATH` alone.
#[test]
fn a_move_starts_a_filter_program_that_only_the_login_path_has() {
    let mut rig = Rig::with_login_folders(&["login-only"]);
    let config = rig.path.join("person-gitconfig");
    fs::write(
        &config,
        "[filter \"stand-in\"]\n\tclean = soyeht-stand-in-filter\n\trequired = true\n",
    )
    .unwrap();
    rig.kill_engine();
    rig.environment
        .push(("GIT_CONFIG_GLOBAL".to_owned(), config.display().to_string()));
    rig.start();
    let started = rig.path.join("filter-started");
    install_login_only(
        &rig,
        "soyeht-stand-in-filter",
        &format!("#!/bin/sh\n: >> '{}'\nexec cat\n", started.display()),
    );

    let (_, work) = clone_of_origin(&rig.path.join("move-filter"));
    // The set-up's git does not have the filter, so it stores the file as it is written.
    fs::write(work.join(".gitattributes"), "*.big filter=stand-in\n").unwrap();
    fs::write(work.join("data.big"), "one\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "a filtered file"]);
    git(&work, &["push", "origin", "main"]);
    fs::write(work.join("data.big"), "one\ntwo\n").unwrap();
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "filter");

    assert_eq!(check(&mut client, &pane)["movable"], true);
    prepare(&mut client, &pane, "move-filter");
    updated(&mut client, "move-filter", "prepared");
    assert!(started.exists(), "no git of the move started the filter");
}

/// The move and the editor run the `git` the person's shell finds first, and so the programs
/// that git finds.
#[test]
fn the_move_and_the_editor_run_the_git_of_the_login_path() {
    let rig = Rig::with_login_folders(&["login-only"]);
    let ran = rig.path.join("login-git");
    install_login_only(
        &rig,
        "git",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec /usr/bin/git \"$@\"\n",
            ran.display()
        ),
    );
    let (_, work) = clone_of_origin(&rig.path.join("login-git-repository"));
    let mut client = rig.client();
    let (workspace, pane) = agent_over(&rig, &mut client, &work, "login-git");

    assert_eq!(check(&mut client, &pane)["movable"], true);
    let moved = fs::read_to_string(&ran).unwrap_or_default();
    assert!(moved.contains("symbolic-ref"), "the move's git: {moved:?}");

    let file = client.open_file(&workspace, "a.txt");
    client.call(
        "file.diff",
        json!({"fileId":file["file"]["fileId"],"revision":file["file"]["revision"]}),
    );
    let edited = fs::read_to_string(&ran).unwrap();
    assert!(
        edited.contains("cat-file blob"),
        "the editor's git: {edited:?}"
    );
}
