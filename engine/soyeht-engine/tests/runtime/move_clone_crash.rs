//! An engine that is killed while git clones a move's project (contract 26, section 5.2): git and
//! what it started go with the engine, and the next start leaves neither a folder nor a process.
//! The origin is an `ssh` address and the `ssh` git runs is the rig's, which never answers, so git
//! is in the middle of the clone when the engine is killed.

use super::move_arrival::{PLAIN, pair_in};
use super::move_check::git;
use super::move_clone::{pair_to_clone, start_ends_the_clone};
use super::*;

/// The `ssh` of a rig: it says which process group it runs in, which is git's, and waits.
fn install_silent_ssh(rig: &Rig) -> PathBuf {
    let group = rig.path.join("ssh-group");
    write_script(
        &rig.path.join("bin/ssh"),
        &format!(
            "#!/bin/sh\nps -o pgid= -p $$ > '{0}.part'\nmv '{0}.part' '{0}'\nexec sleep 600\n",
            group.display()
        ),
    );
    group
}

/// The processes of a group that still run. One that ended and waits to be reaped does not.
struct Group(u32);

impl Group {
    fn running(&self) -> Vec<String> {
        let listing = Command::new("ps")
            .args(["-A", "-o", "pgid=,stat=,args="])
            .output()
            .unwrap();
        assert!(listing.status.success());
        String::from_utf8_lossy(&listing.stdout)
            .lines()
            .filter(|line| {
                let mut fields = line.split_whitespace();
                fields.next() == Some(self.0.to_string().as_str())
                    && fields.next().is_some_and(|state| !state.starts_with('Z'))
            })
            .map(str::to_owned)
            .collect()
    }
}

/// A test that fails leaves no process of its own behind.
impl Drop for Group {
    fn drop(&mut self) {
        if !self.running().is_empty() {
            let ended = Command::new("kill")
                .args(["-KILL", &format!("-{}", self.0)])
                .status();
            // ignored: the test has failed already, and says why.
            drop(ended);
        }
    }
}

#[test]
fn an_engine_killed_while_git_clones_leaves_no_process_and_no_folder() {
    // git looks for `ssh` on the launch `PATH`: the target's login shell keeps the rig's first.
    let mut pair = pair_in("clone-killed", &PLAIN, &PLAIN, |source| {
        vec![("SHELL".to_owned(), Rig::shell_keeping_path(&source.path))]
    });
    git(
        &pair.work,
        &[
            "remote",
            "set-url",
            "origin",
            "ssh://git@origin.invalid/team/origin.git",
        ],
    );
    pair.carry_to_clone("clone-kill");
    let said = install_silent_ssh(&pair.target);
    pair.app.call(
        "move.materialize",
        json!({"moveId":"clone-kill","trustWorktree":true,"idempotencyKey":"materialize-kill"}),
    );
    wait_until("git waits for the origin", || said.exists());
    let group = Group(fs::read_to_string(&said).unwrap().trim().parse().unwrap());
    let staging = pair.target.path.join("projects/.soyeht-clone-clone-kill");
    assert!(staging.join(".git").exists());
    let cloning = group.running();
    assert!(
        cloning.iter().any(|line| line.contains("clone")),
        "git runs in the group: {cloning:?}"
    );

    pair.target.kill_engine();
    wait_until("no process of the clone outlives the engine", || {
        group.running().is_empty()
    });

    start_ends_the_clone(&mut pair, "clone-kill", &staging);
}

#[test]
fn a_start_removes_the_folder_of_a_move_that_ended_and_no_other() {
    let mut pair = pair_to_clone("clone-swept", "clone-swept");
    pair.to.call(
        "move.cancel",
        json!({"moveId":"clone-swept","idempotencyKey":"cancel-swept"}),
    );
    pair.target.kill_engine();
    let projects = pair.target.path.join("projects");
    // What something wrote again after the move ended, and folders that are a person's.
    let leftover = projects.join(".soyeht-clone-clone-swept");
    let by_hand = projects.join(".soyeht-clone-notes");
    let project = projects.join("mine");
    for folder in [&leftover, &by_hand, &project] {
        fs::create_dir_all(folder.join(".git")).unwrap();
    }

    pair.target.start();

    wait_until("the folder of the move is removed", || !leftover.exists());
    assert!(by_hand.exists() && project.exists());
}
