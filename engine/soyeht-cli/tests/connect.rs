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
    let directory = scratch_dir("connect-absent");
    let output = bridge(&directory).wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains(r#""kind":"no_engine""#), "{said}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn it_carries_the_engines_bytes_after_the_greeting_and_ends_when_its_input_does() {
    let directory = scratch_dir("connect");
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
