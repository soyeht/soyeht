//! What a terminal's shell is given of the person's login session, and what it is not (ADR 0210).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_platform::testing::scratch_dir;
use soyeht_ptyd::{client::Client, wire::ProcessKind};
use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

mod support;
use support::*;

/// What the supervisor has and no process it starts may see.
const KEPT_OUT: [(&str, &str); 4] = [
    ("SOYEHT_PROFILE", "dev"),
    ("SOYEHT_PANE_BINDING", "of-another-pane"),
    ("API_TOKEN", "secret"),
    ("NOTIFY_SOCKET", "/run/notify"),
];

/// A supervisor whose whole environment is `own` and [`KEPT_OUT`], beside a `systemctl` that
/// prints the file `manager` of its folder, and fails while there is none.
fn supervisor(own: &[(&str, &str)]) -> Daemon {
    let directory = scratch_dir("ptyd");
    let tool = directory.join("systemctl");
    let says = directory.join("manager");
    fs::write(&tool, format!("#!/bin/sh\nexec cat '{}'\n", says.display())).unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", directory.display());
    let child = Daemon::command(&directory)
        .env_clear()
        .env("PATH", path)
        .envs(KEPT_OUT)
        .envs(own.iter().copied())
        .spawn()
        .unwrap();
    Daemon { child, directory }
}

/// The variables a process of `kind` starts with, as its shell prints them.
fn environment(daemon: &Daemon, client: &mut Client, kind: ProcessKind) -> String {
    let mut config = daemon.shell();
    let printed = Path::new(&config.cwd).join(&config.instance_key);
    config.kind = kind;
    config.argv = vec![
        "/bin/sh".into(),
        "-c".into(),
        "export -p > \"$0\"".into(),
        printed.to_string_lossy().into_owned(),
    ];
    let instance = spawn(client, config);
    assert_eq!(exit_code(client, &instance), Some(0));
    let variables = fs::read_to_string(printed).unwrap();
    for (name, _) in KEPT_OUT {
        assert!(!variables.contains(name), "{name} in {variables}");
    }
    variables
}

#[test]
fn a_terminal_has_the_session_the_supervisor_started_in_and_an_adapter_does_not() {
    let session = if cfg!(target_os = "macos") {
        ("SSH_AUTH_SOCK", "/session/agent")
    } else {
        ("XDG_RUNTIME_DIR", "/session/runtime")
    };
    let daemon = supervisor(&[session]);
    let mut client = daemon.connect(1);
    let (name, value) = session;
    let terminal = environment(&daemon, &mut client, ProcessKind::Pty);
    assert!(
        terminal.contains(name) && terminal.contains(value),
        "{terminal}"
    );
    let adapter = environment(&daemon, &mut client, ProcessKind::PipesAcp);
    assert!(!adapter.contains(name), "{adapter}");
}

/// The unit of the supervisor starts before the desktop: the screen is known to the user manager
/// only later.
#[cfg(target_os = "linux")]
#[test]
fn a_terminal_has_the_screen_that_came_after_the_supervisor() {
    let daemon = supervisor(&[("XDG_RUNTIME_DIR", "/session/runtime")]);
    let before = environment(&daemon, &mut daemon.connect(1), ProcessKind::Pty);
    assert!(!before.contains("WAYLAND_DISPLAY"), "{before}");
    fs::write(
        daemon.directory.join("manager"),
        "WAYLAND_DISPLAY=wayland-7\nMANAGER_SECRET=x\nXDG_DATA_DIRS=$'/a b:/usr/share'\n",
    )
    .unwrap();
    // A new engine connection asks again at once; the same one would within seconds. On a loaded
    // machine the manager can miss its one second, so a few connections ask.
    let after = (2..=6)
        .map(|generation| environment(&daemon, &mut daemon.connect(generation), ProcessKind::Pty))
        .find(|after| after.contains("wayland-7"))
        .expect("no terminal was given the manager's screen");
    for given in ["wayland-7", "/a b:/usr/share", "/session/runtime"] {
        assert!(after.contains(given), "{given} not in {after}");
    }
    assert!(!after.contains("MANAGER_SECRET"), "{after}");
}

/// A manager that hangs, or says more than it may, costs a terminal a moment and nothing else.
#[cfg(target_os = "linux")]
#[test]
fn a_terminal_starts_with_the_supervisors_own_values_when_the_manager_is_no_use() {
    use std::time::{Duration, Instant};
    const HANG: Duration = Duration::from_secs(60);
    let daemon = supervisor(&[("SSH_AUTH_SOCK", "/own/agent")]);
    let says = daemon.directory.join("manager");
    fs::write(
        &says,
        format!("SSH_AUTH_SOCK=/managers\nLONG={}\n", "x".repeat(300_000)),
    )
    .unwrap();
    let too_long = environment(&daemon, &mut daemon.connect(1), ProcessKind::Pty);
    assert!(too_long.contains("/own/agent"), "{too_long}");

    let tool = daemon.directory.join("systemctl");
    fs::write(&tool, format!("#!/bin/sh\nsleep {}\n", HANG.as_secs())).unwrap();
    let mut client = daemon.connect(2);
    let began = Instant::now();
    let hung = environment(&daemon, &mut client, ProcessKind::Pty);
    // About two seconds; the bound is what a loaded machine can keep.
    assert!(began.elapsed() < HANG / 2, "{:?}", began.elapsed());
    assert!(hung.contains("/own/agent"), "{hung}");
}
