#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `soyeht __session-hook` against an engine that stops answering: the harness waits for the hook
//! before every tool call, so it gives up well before the harness would end it.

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
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// What an engine says before it stops: nothing, or the whole opening and no answer after it.
fn greet(engine: &mut Stream) {
    write_json(
        &mut *engine,
        &json!({"jsonrpc":"2.0","method":"auth.challenge",
            "params":{"nonce":"AAAA","engineId":"engine"}}),
    )
    .unwrap();
    let hello: serde_json::Value = read_json(&mut *engine).unwrap().unwrap();
    write_json(
        &mut *engine,
        &json!({"jsonrpc":"2.0","id":hello["id"],"result":{"engineVersion":"0",
            "protocolVersion":PROTOCOL_VERSION,"connectionId":"c","role":"agent",
            "capabilities":[],"dbId":"d"}}),
    )
    .unwrap();
}

#[test]
fn a_hook_whose_engine_stops_answering_ends_quietly_before_its_harness_ends_it() {
    for greeted in [false, true] {
        let directory = scratch_dir("next-h");
        let listener = Listener::bind(&directory.join(ENGINE_SOCKET)).unwrap();
        let started = Instant::now();
        let mut hook = Command::new(env!("CARGO_BIN_EXE_soyeht"))
            .args(["--profile", "dev", "--data-dir"])
            .arg(&directory)
            .args(["__session-hook", "registry.claude-acp"])
            .env(PANE_BINDING_ENV, "binding")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let payload = json!({"session_id":"s","hook_event_name":"PreToolUse"});
        hook.stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let mut engine = listener.accept().unwrap();
        if greeted {
            greet(&mut engine);
        }
        let output = hook.wait_with_output().unwrap();
        let took = started.elapsed();
        assert!(output.status.success(), "{greeted}");
        assert_eq!(output.stdout, b"{}\n", "{greeted}");
        assert!(
            took < Duration::from_secs(HOOK_TIMEOUT_SECONDS),
            "{greeted}: {took:?}"
        );
        drop(engine);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
