//! An engine that is killed while git clones a move's project (contract 26, section 5.2): git and
//! what it started go with the engine, and the next start leaves neither a folder nor a process.
//! The origin is an `ssh` address and the `ssh` git runs is the rig's, which never answers, so git
//! is in the middle of the clone when the engine is killed.

use super::move_arrival::pair;
use super::move_check::git;
use super::move_clone::start_ends_the_clone;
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
    let mut pair = pair("clone-killed");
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
fn a_start_removes_a_clone_folder_no_move_owns_and_nothing_else() {
    let mut rig = Rig::new();
    rig.kill_engine();
    let projects = rig.path.join("projects");
    let leftover = projects.join(".soyeht-clone-gone");
    fs::create_dir_all(leftover.join(".git")).unwrap();
    fs::write(leftover.join("half-written"), "half").unwrap();
    let kept = projects.join("mine");
    fs::create_dir(&kept).unwrap();

    rig.start();

    wait_until("the folder of no move is removed", || !leftover.exists());
    assert!(kept.exists());
}
