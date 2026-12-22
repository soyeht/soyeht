//! A carried `.gitattributes` can hand a file to a filter, and a carried `.lfsconfig` can name the
//! server Git LFS asks for it. The checkout on the target must leave pointers as they are and
//! contact nobody. The filter below behaves as `git lfs smudge` does: it honours
//! `GIT_LFS_SKIP_SMUDGE`, and otherwise leaves a mark where it would have gone to the network.
//!
//! One test, because it sets the process's environment.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, Received};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn the_checkout_on_the_target_never_asks_a_server_the_sender_chose() {
    let pair = pair();
    let markers = pair.lab.path("markers");
    fs::create_dir_all(&markers).unwrap();
    let smudge = pair.lab.path("smudge.sh");
    fs::write(
        &smudge,
        format!(
            "#!/bin/sh\nif [ -z \"$GIT_LFS_SKIP_SMUDGE\" ]; then echo asked >> '{}/server'; fi\ncat\n",
            markers.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&smudge, fs::Permissions::from_mode(0o755)).unwrap();
    let global = pair.lab.path("gitconfig");
    fs::write(
        &global,
        format!(
            "[filter \"lfs\"]\n\tsmudge = {}\n\tclean = cat\n",
            smudge.display()
        ),
    )
    .unwrap();
    // The machine's own settings stay out: a system `filter.lfs.process` (`git lfs install
    // --system`) is run in place of the `smudge` above, and an inherited `GIT_LFS_SKIP_SMUDGE`
    // would hide whether the move sets it.
    // SAFETY: this file holds one test, so no other thread reads or writes the environment.
    unsafe {
        std::env::set_var("GIT_CONFIG_GLOBAL", &global);
        std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
        std::env::remove_var("GIT_LFS_SKIP_SMUDGE");
    }

    let head = git(&pair.target, &["rev-parse", "HEAD"]);
    let work = craft_commit(
        &pair.target,
        &head,
        &[
            (".gitattributes", Node::File("*.bin filter=lfs\n")),
            (
                ".lfsconfig",
                Node::File("[lfs]\n\turl = http://127.0.0.1:9/\n"),
            ),
            ("x.bin", Node::File("pointer\n")),
            ("a.txt", Node::File("one\ntwo\nthree\n")),
        ],
    );
    let received = Received {
        move_id: MOVE_ID.to_owned(),
        branch: "main".to_owned(),
        head: head.clone(),
        staged: None,
        work: Some(work.clone()),
    };

    // The control: the same checkout with no care asks.
    let control = pair.lab.path("control");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            control.to_str().unwrap(),
            &head,
        ],
    );
    let status = Command::new("git")
        .current_dir(&control)
        .args(["read-tree", "-m", "-u", &head, &work])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        markers.join("server").exists(),
        "the control must reach the server"
    );
    fs::remove_file(markers.join("server")).unwrap();

    let arrival = pair.lab.path("arrival");
    git(
        &pair.target,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            arrival.to_str().unwrap(),
            &head,
        ],
    );
    carry::apply(&arrival, &rules(), &received).unwrap();
    assert!(
        !markers.join("server").exists(),
        "the move reached for a server"
    );
    assert_eq!(
        fs::read_to_string(arrival.join("x.bin")).unwrap(),
        "pointer\n"
    );
}
