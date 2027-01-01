#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `soyeht __session-hook` against an engine that stops answering: the harness waits for the hook
//! before every tool call, so it gives up well before the harness would end it, after one more
//! try when it has the session to tell.

use serde_json::json;
use soyeht_platform::{
    local::{Listener, Stream},
    testing::scratch_dir,
};
use soyeht_protocol::{
    frame::{read_json, write_json},
    handshake::{HOOK_TIMEOUT_SECONDS, PANE_BINDING_ENV},
    limits::PROTOCOL_VERSION,
    profile::ENGINE_SOCKET,
};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// What an engine says before it stops: nothing, or the whole opening and no answer after it.
fn greet(engine: &mut Stream) {
    greet_slowly(engine, Duration::ZERO);
}

/// [`greet`] with a wait before each of its two frames.
fn greet_slowly(engine: &mut Stream, wait: Duration) {
    std::thread::sleep(wait);
    write_json(
        &mut *engine,
        &json!({"jsonrpc":"2.0","method":"auth.challenge",
            "params":{"nonce":"AAAA","engineId":"engine"}}),
    )
    .unwrap();
    let hello: serde_json::Value = read_json(&mut *engine).unwrap().unwrap();
    std::thread::sleep(wait);
    write_json(
        &mut *engine,
        &json!({"jsonrpc":"2.0","id":hello["id"],"result":{"engineVersion":"0",
            "protocolVersion":PROTOCOL_VERSION,"connectionId":"c","role":"agent",
            "capabilities":[],"dbId":"d"}}),
    )
    .unwrap();
}

/// The hook of `event` in a pane, told to an engine at the listener this gives.
fn run_hook(directory: &std::path::Path, event: &str) -> (Listener, Child) {
    let listener = Listener::bind(&directory.join(ENGINE_SOCKET)).unwrap();
    let mut hook = Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .args(["--profile", "dev", "--data-dir"])
        .arg(directory)
        .args(["__session-hook", "registry.claude-acp"])
        .env(PANE_BINDING_ENV, "binding")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = json!({"session_id":"s","hook_event_name":event,"source":"startup"});
    hook.stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    (listener, hook)
}

/// The hook ended with nothing for its harness to do, before the harness would have ended it.
fn ends_quietly(hook: Child, started: Instant) {
    let output = hook.wait_with_output().unwrap();
    let took = started.elapsed();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"{}\n");
    assert!(took < Duration::from_secs(HOOK_TIMEOUT_SECONDS), "{took:?}");
}

#[test]
fn a_hook_whose_engine_stops_answering_ends_quietly_before_its_harness_ends_it() {
    for greeted in [false, true] {
        let directory = scratch_dir("next-h");
        let started = Instant::now();
        let (listener, hook) = run_hook(&directory, "PreToolUse");
        let mut engine = listener.accept().unwrap();
        if greeted {
            greet(&mut engine);
        }
        ends_quietly(hook, started);
        drop(engine);
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn a_bind_the_engine_did_not_answer_is_told_again() {
    let directory = scratch_dir("next-h");
    let started = Instant::now();
    let (listener, hook) = run_hook(&directory, "SessionStart");
    let (told, binds) = mpsc::channel();
    // The first connection takes the bind and says nothing; the second takes it and closes.
    std::thread::spawn(move || {
        let bind = |engine: &mut Stream| {
            greet(engine);
            let request: serde_json::Value = read_json(engine).unwrap().unwrap();
            let attempt = request["params"]["attemptId"].clone();
            told.send((request["method"].clone(), attempt)).unwrap();
        };
        let mut silent = listener.accept().unwrap();
        bind(&mut silent);
        bind(&mut listener.accept().unwrap());
        drop(silent);
    });
    let [first, again] = [0, 1].map(|_| {
        let told = binds.recv_timeout(Duration::from_secs(HOOK_TIMEOUT_SECONDS));
        told.unwrap()
    });
    assert_eq!(first.0, "pane.view.bind");
    // The second try names the same run of the hook, so the engine takes one of the two.
    assert!(first.1.is_string(), "{first:?}");
    assert_eq!(first, again);
    ends_quietly(hook, started);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_hook_ends_by_its_own_deadline_however_slowly_the_engine_answers() {
    let directory = scratch_dir("next-h");
    let started = Instant::now();
    let (listener, hook) = run_hook(&directory, "SessionStart");
    // Each read waits less than its own timeout, and together they pass what the harness gives.
    std::thread::spawn(move || {
        let mut engine = listener.accept().unwrap();
        greet_slowly(&mut engine, Duration::from_millis(1800));
        std::thread::sleep(Duration::from_secs(HOOK_TIMEOUT_SECONDS * 2));
    });
    ends_quietly(hook, started);
    let logs = std::fs::read_dir(directory.join("logs")).unwrap();
    let logged: String = logs
        .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    assert!(logged.contains(r#""kind":"deadline""#), "{logged}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_program_whose_reader_has_gone_ends_quietly_with_status_zero() {
    let directory = scratch_dir("next-p");
    let folder = directory.to_str().unwrap();
    let status = ["--data-dir", folder, "models", "status"];
    for (program, arguments) in [
        (env!("CARGO_BIN_EXE_soyeht"), &["--version"][..]),
        (env!("CARGO_BIN_EXE_soyeht-avatar-build"), &status[..]),
    ] {
        let mut child = Command::new(program)
            .args(arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{program}: {:?}", output.status);
        assert!(output.stderr.is_empty(), "{program}: {:?}", output.stderr);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_bind_connects_again_when_the_engine_closes_the_first_connection() {
    let (told, binds) = mpsc::channel();
    let directory = scratch_dir("next-h");
    let started = Instant::now();
    let (listener, hook) = run_hook(&directory, "SessionStart");
    std::thread::spawn(move || {
        drop(listener.accept().unwrap());
        let mut engine = listener.accept().unwrap();
        greet(&mut engine);
        let request: serde_json::Value = read_json(&mut engine).unwrap().unwrap();
        told.send(request["method"].clone()).unwrap();
    });
    let bind = binds.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(bind, "pane.view.bind");
    ends_quietly(hook, started);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn experiment_hook_without_engine_ends_quietly_before_harness_timeout() {
    let directory = scratch_dir("next-eh");
    let started = Instant::now();
    let mut hook = Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .args(["--profile", "dev", "--data-dir"])
        .arg(&directory)
        .args(["__experiment-hook", "cap"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    hook.stdin.take().unwrap().write_all(b"{bad").unwrap();
    ends_quietly(hook, started);
    std::fs::remove_dir_all(directory).unwrap();
}
