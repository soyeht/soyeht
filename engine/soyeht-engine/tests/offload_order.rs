//! A slow read that runs off the Core lock must not hold back the requests behind it on the
//! same connection (ADR 0079, ADR 0095). The editor asks for `file.diff` after every
//! `file.open`; `git` is the slow part, and a person who clicks the next file meanwhile waits
//! for text, not for the diff of the file before.
//! The fixture is a POSIX shell `git` that waits until the test lets it go, so the check runs where
//! there is a shell: what is answered meanwhile did not wait for `git`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::json;
use soyeht_platform::testing::Held;
use std::{fs, path::Path, process::Command, thread, time::Duration};
use support::{Rig, wait_until, waits_while_held, write_script};

fn git(repository: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args([
            "-c",
            "user.name=Writer",
            "-c",
            "user.email=w@example.invalid",
        ])
        .args(arguments)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Puts a `git` ahead of the real one on the path the engine starts git from, the launch `PATH`
/// of a rig with a search path of its own, that waits while [`hold_git`] holds it.
fn install_held_git(rig: &Rig) {
    let search = std::env::var("PATH").unwrap();
    let shim = rig.path.join("bin/git");
    fs::create_dir_all(shim.parent().unwrap()).unwrap();
    let wait = waits_while_held(&rig.path.join("test-hold-git"), "git");
    write_script(
        &shim,
        &format!("#!/bin/sh\nPATH='{search}'\n{wait}\nexec git \"$@\"\n"),
    );
}

fn hold_git(rig: &Rig) -> Held {
    Held::at(rig.path.join("test-hold-git")).unwrap()
}

#[test]
fn a_slow_file_diff_does_not_hold_back_the_next_file_on_its_connection() {
    let rig = Rig::with_own_search_path();
    let repository = rig.path.join("order-repository");
    fs::create_dir_all(&repository).unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(repository.join(name), format!("{name}\nline two\n")).unwrap();
    }
    git(&repository, &["init", "-q"]);
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-qm", "baseline"]);
    install_held_git(&rig);

    let mut client = rig.client();
    let workspace = client.add_workspace(&repository, "order-workspace");

    let first = client.open_file(&workspace, "a.txt");
    assert_eq!(first["viewport"]["lines"][0]["text"], "a.txt");
    let file_id = first["file"]["fileId"].as_str().unwrap();
    let revision = first["file"]["revision"].as_str().unwrap();

    let held = hold_git(&rig);
    let diff = client.send("file.diff", json!({"fileId":file_id,"revision":revision}));
    let second = client.open_file(&workspace, "b.txt");
    assert_eq!(second["viewport"]["lines"][0]["text"], "b.txt");
    let read = client.call(
        "file.read",
        json!({"fileId":second["file"]["fileId"],"fromLine":0,"lineCount":10}),
    );
    assert_eq!(read["lines"][0]["text"], "b.txt");
    wait_until("the git of the diff", || held.reached("git"));
    assert!(
        !client.has_reply(diff),
        "file.open and file.read waited behind the file.diff of the file before"
    );
    drop(held);

    let reply = client.wait(diff);
    assert!(reply.get("error").is_none(), "{reply}");
}

/// The connection stops reading at the ninth diff until one ends, and every reply still arrives.
#[test]
fn a_connection_reads_on_while_at_most_eight_of_its_diffs_are_in_progress() {
    const CAP: usize = 8;
    let rig = Rig::with_own_search_path();
    let repository = rig.path.join("cap-repository");
    fs::create_dir_all(&repository).unwrap();
    fs::write(repository.join("a.txt"), "a\n").unwrap();
    git(&repository, &["init", "-q"]);
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-qm", "baseline"]);
    install_held_git(&rig);
    let mut client = rig.client();
    let workspace = client.add_workspace(&repository, "cap-workspace");
    let opened = client.open_file(&workspace, "a.txt");
    let file_id = opened["file"]["fileId"].clone();
    let revision = opened["file"]["revision"].clone();

    let held = hold_git(&rig);
    let diffs = (0..=CAP)
        .map(|_| client.send("file.diff", json!({"fileId":file_id,"revision":revision})))
        .collect::<Vec<_>>();
    let status = client.send("engine.status", json!({}));
    wait_until("the git of a diff", || held.reached("git"));
    // Time to answer the status, were it read: a connection that reads on answers it here.
    thread::sleep(Duration::from_millis(500));
    drop(held);
    assert!(client.wait(status).get("error").is_none());
    assert!(
        diffs.iter().any(|diff| client.has_reply(*diff)),
        "a request behind {} diffs was read before one of them ended",
        CAP + 1
    );
    for diff in diffs {
        assert!(client.wait(diff).get("error").is_none());
    }
}
