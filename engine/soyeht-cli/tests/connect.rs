#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `soyeht connect`, the program a client's `ssh` runs (contract 22, section 4.1): what it writes
//! on standard output, how it ends when either side does, and its status with no engine.

use soyeht_platform::{local::Listener, testing::scratch_dir};
use soyeht_protocol::{client_policy::REMOTE_BRIDGE_GREETING, profile::ENGINE_SOCKET};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

fn bridge(directory: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .args(["--profile", "dev", "--data-dir"])
        .arg(directory)
        .arg("connect")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn with_no_engine_it_writes_nothing_on_standard_output_and_exits_with_three() {
    let directory = scratch_dir("next-a");
    let output = bridge(&directory).wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains(r#""kind":"no_engine""#), "{said}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn it_carries_the_engines_bytes_after_the_greeting_and_ends_when_its_input_does() {
    let directory = scratch_dir("next-c");
    let listener = Listener::bind(&directory.join(ENGINE_SOCKET)).unwrap();
    let mut child = bridge(&directory);
    let mut engine = listener.accept().unwrap();
    engine.write_all(b"\x02\x00\x00\x00\x01\n").unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"typed").unwrap();
    let mut typed = [0; 5];
    engine.read_exact(&mut typed).unwrap();
    assert_eq!(&typed, b"typed");

    let expected = format!("\n{REMOTE_BRIDGE_GREETING}\n\x02\x00\x00\x00\x01\n");
    let mut read = vec![0; expected.len()];
    let mut stdout = child.stdout.take().unwrap();
    stdout.read_exact(&mut read).unwrap();
    assert_eq!(read, expected.as_bytes());

    // The client goes away: the bridge ends, and so does its connection to the engine.
    drop(stdin);
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_eq!(engine.read(&mut typed).unwrap(), 0);
    std::fs::remove_dir_all(directory).unwrap();
}

/// A `soyeht connect --start` with its own home and the tools of `tools` as the only ones the
/// service manager's commands can be found among, so nothing of this machine is asked or started.
#[cfg(unix)]
fn start_in(
    home: &Path,
    tools: &Path,
    directory: &Path,
    arguments: &[&str],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .args(["--profile", "dev", "--data-dir"])
        .arg(directory)
        .args(arguments)
        .env_remove("XDG_CONFIG_HOME")
        .env("HOME", home)
        // Only the stand-ins: the real service manager, with the real labels, is out of reach.
        .env("PATH", tools)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A `launchctl` and a `systemctl` (shell scripts that call nothing outside the shell) that answer `script` (a shell `case` on their arguments).
#[cfg(unix)]
fn tools(directory: &Path, script: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let tools = directory.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    for name in ["launchctl", "systemctl"] {
        let file = tools.join(name);
        std::fs::write(
            &file,
            format!("#!/bin/sh\ncase \" $* \" in\n{script}\nesac\n"),
        )
        .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    tools
}

#[cfg(unix)]
#[test]
fn start_with_no_services_registered_exits_with_five_and_starts_nothing() {
    let root = scratch_dir("next-5");
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let data = root.join("d-next");
    // Every command of the service manager says no: no job is loaded, no unit is enabled.
    let tools = tools(&root, "*) exit 1;;");
    let output = start_in(&home, &tools, &data, &["connect", "--start"]);
    assert_eq!(output.status.code(), Some(5));
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains(r#""kind":"not_registered""#), "{said}");
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn start_the_service_manager_refuses_exits_with_six_and_says_its_kinds() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch_dir("next-6");
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let data = root.join("d-next");
    let programs = root.join("programs-next");
    std::fs::create_dir_all(&programs).unwrap();
    for name in ["soyeht-engine", "soyeht-ptyd"] {
        std::fs::write(programs.join(name), b"").unwrap();
        std::fs::set_permissions(programs.join(name), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    // Both are registered and loaded and none runs; asked to start, the service manager refuses.
    let tools = tools(
        &root,
        "*\" kickstart \"*|*\" start \"*|*\" is-active \"*) exit 1;;\n*) exit 0;;",
    );
    let install = start_in(
        &home,
        &tools,
        &data,
        &[
            "service",
            "install",
            "--programs",
            programs.to_str().unwrap(),
        ],
    );
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    let output = start_in(&home, &tools, &data, &["connect", "--start"]);
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains(r#""kind":"not_started""#), "{said}");
    assert!(said.contains("cli.connect_start_refused"), "{said}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_data_directory_that_is_not_the_apps_is_refused_before_anything_is_tried() {
    let directory = scratch_dir("plain-c");
    std::fs::remove_dir_all(&directory).unwrap();
    for arguments in [&["connect"][..], &["connect", "--start"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_soyeht"))
            .args(["--profile", "dev", "--data-dir"])
            .arg(&directory)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(said.contains(r#""kind":"data_directory""#), "{said}");
    }
    // Nothing was made: not the directory, nor a lock in it.
    assert!(!directory.exists());
}

#[test]
fn an_argument_it_does_not_know_is_status_one_with_one_line_that_has_a_kind() {
    let directory = scratch_dir("next-u");
    for arguments in [
        &["connect", "--bogus"][..],
        &["connect", "--start", "x"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_soyeht"))
            .args(["--profile", "dev", "--data-dir"])
            .arg(&directory)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(said.contains(r#""kind":"usage""#), "{said}");
    }
    std::fs::remove_dir_all(directory).unwrap();
}
