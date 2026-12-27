//! An update writes a new engine over the one that runs (the Mac app, a deb package, a newer
//! AppImage). The engine starts the new program in its own process, and the supervisor, the
//! terminals and an agent in the middle of a turn go on as if nothing had happened (ADR 0130).
//! Windows has none of this: its installer ends the engine (ADR 0123).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[path = "support/disk_gate.rs"]
mod disk_gate;
mod support;
use support::*;

/// The engine looks at its file three times, ten seconds apart, before it takes the new one.
const NOTICE: Duration = Duration::from_secs(45);

/// Starts the shipped engine from `programs`: the engine of the rig has another `main`.
fn start_shipped_engine(rig: &mut Rig, programs: &Path) {
    rig.kill_engine();
    let mut engine = Command::new(programs.join("soyeht-engine"));
    without_developer_git_config(&mut engine);
    let home = rig.path.join("home");
    fs::create_dir(&home).unwrap();
    let log = fs::File::create(rig.path.join("shipped.log")).unwrap();
    engine
        .args(["--listen", "127.0.0.1:0", "--data-dir"])
        .arg(&rig.path)
        // It reads the usage of the home's person: here nobody's.
        .env("HOME", home)
        .env("PATH", rig.engine_path())
        .env("ZDOTDIR", &rig.path)
        .stdout(Stdio::null())
        .stderr(log);
    rig.engine = Some(engine.spawn().unwrap());
    wait_until("the shipped engine to listen", || listens(rig));
}

fn listens(rig: &Rig) -> bool {
    soyeht_platform::local::connect(&rig.path.join("engine.sock")).is_ok()
}

/// The number each start of an engine raises. It is read from the database, because an engine that
/// stops closes the connection of whoever asks it.
fn generation(rig: &Rig) -> u64 {
    rig.database_probe().engine_generation().unwrap()
}

#[test]
fn an_engine_whose_program_is_replaced_goes_on_as_the_new_one_with_every_pane() {
    let mut rig = Rig::new();
    let programs = rig.path.join("programs");
    fs::create_dir(&programs).unwrap();
    for name in ["soyeht-engine", "soyeht-mcp"] {
        fs::copy(sibling_binary(name), programs.join(name)).unwrap();
    }
    start_shipped_engine(&mut rig, &programs);
    let (mut client, agent) = rig.agent();
    let (_, terminal) = client.create(&rig);
    let session = start_held_turn(&mut client, &agent);
    wait_until("the turn to start", || {
        rig.held_turn(&session, "started").exists()
    });
    let pids =
        |client: &mut Client| [&agent, &terminal].map(|pane| client.pane(pane)["pid"].clone());
    let before = pids(&mut client);
    assert!(before.iter().all(|pid| pid.is_u64()), "{before:?}");
    let first = generation(&rig);
    drop(client);

    let staged = programs.join(".soyeht-engine.new");
    fs::copy(sibling_binary("soyeht-engine"), &staged).unwrap();
    fs::rename(&staged, programs.join("soyeht-engine")).unwrap();

    let deadline = Instant::now() + NOTICE + assertion_timeout();
    while generation(&rig) == first || !listens(&rig) {
        assert!(
            Instant::now() < deadline,
            "the engine never took the new program"
        );
        thread::sleep(Duration::from_millis(200));
    }
    let ended = rig.engine.as_mut().unwrap().try_wait().unwrap();
    assert!(ended.is_none(), "the same process goes on: {ended:?}");
    assert!(rig.ptyd.try_wait().unwrap().is_none());

    let mut client = rig.client();
    wait_until("the supervisor to be connected again", || {
        client.call("engine.status", json!({}))["ptyd"]["connected"] == true
    });
    assert_eq!(pids(&mut client), before);
    fs::write(rig.held_turn(&session, "release"), "").unwrap();
    client.wait_state(&agent, "idle");
    let mut watcher = rig.client();
    watcher.tail(&terminal);
    disk_gate::assert_prints(&mut client, &terminal, &mut watcher);
}
