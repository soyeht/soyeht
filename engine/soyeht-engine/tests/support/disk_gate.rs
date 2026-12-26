//! A gate at the disk work of a request (`Hooks::before_disk_work`), and the check that the engine
//! serves the others while the work waits there. It is a part of each test program that names it.
//!
//! A piece of work is known by the name it gives the hook: the method of its request, or another word
//! when no request does it (`session/prompt` is the read of the files of the next message). A rig has
//! one gate at a time: closing another one takes its place.
// Each program uses a part of it.
#![allow(dead_code)]

use crate::support::{Client, Rig, assertion_timeout, wait_until};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_protocol::frame;
use std::{fs, time::Instant};
use uuid::Uuid;

/// What the engine reads before each piece of disk work, and what it writes while it waits there.
const GATE: &str = "test-hold-disk-work";
const HELD: &str = "test-disk-work-held";
/// The line it writes there for a request that does its disk work while it holds the lock.
const UNDER_THE_LOCK: &str = "under the lock";
/// The line it writes there when it let a request go by itself.
const GIVEN_UP: &str = "given up";

/// Holds back the disk work named `method` until it is dropped.
pub struct Gate<'a>(&'a Rig);

impl<'a> Gate<'a> {
    pub fn close(rig: &'a Rig, method: &str) -> Self {
        fs::write(rig.path.join(GATE), method).unwrap();
        Self(rig)
    }

    /// How many requests wait at the gate. A request that holds the lock there is what these tests
    /// are against. The engine also lets a request go after a while, whatever the test does: a host
    /// too slow for that says nothing about the lock, and fails under its own name.
    pub fn holding(&self) -> usize {
        let held = fs::read_to_string(self.0.path.join(HELD)).unwrap_or_default();
        let says = |note: &str| held.lines().any(|line| line == note);
        assert!(
            !says(UNDER_THE_LOCK),
            "the request does its disk work under the Core lock"
        );
        assert!(
            !says(GIVEN_UP),
            "the hold limit passed on a slow host before the test was done with the gate"
        );
        held.lines().count()
    }

    pub fn wait_for(&self, requests: usize) {
        wait_until("the disk work of the request", || {
            self.holding() == requests
        });
    }

    /// Keeps the gate closed while the engine that waits at it is killed. What it returns opens it,
    /// and checks that the engine waited there to its end.
    pub fn outlive_the_engine(self) -> impl FnOnce() + use<> {
        assert_eq!(self.holding(), 1);
        let root = self.0.path.clone();
        std::mem::forget(self);
        move || {
            let held = fs::read_to_string(root.join(HELD)).unwrap();
            assert_eq!(held.lines().count(), 1, "the engine left the gate: {held}");
            fs::remove_file(root.join(GATE)).unwrap();
        }
    }
}

impl Drop for Gate<'_> {
    fn drop(&mut self) {
        fs::remove_file(self.0.path.join(GATE)).unwrap();
    }
}

/// Asks `client`'s shell pane to print something new and reads until `watcher` gets it.
pub fn assert_prints(client: &mut Client, pane: &str, watcher: &mut Client) {
    // The sum is in what the shell prints and not in the echo of what is typed.
    client.call(
        "pane.input",
        json!({"paneId":pane,"bytes":STANDARD.encode("echo printed-$((40+2))\n"),
            "idempotencyKey":Uuid::new_v4().to_string()}),
    );
    let deadline = Instant::now() + assertion_timeout();
    let mut shown = Vec::new();
    while !String::from_utf8_lossy(&shown).contains("printed-42") {
        assert!(Instant::now() < deadline, "the shell never printed");
        let frame = frame::Frame::read_from(&mut watcher.socket).unwrap();
        if let frame::Frame::Terminal { bytes, .. } = frame.expect("the engine closed the watcher")
        {
            shown.extend(bytes);
        }
    }
}

/// Sends a request that reads the disk, holds it there, and checks that the others are served
/// meanwhile. Returns the reply it gets once the gate opens.
pub fn reply_after_the_others(rig: &Rig, asker: &mut Client, method: &str, params: Value) -> Value {
    let request = others_served_during(rig, method, || asker.send(method, params));
    asker.wait(request)
}

/// Holds the disk work named `method` that follows from what `ask` does, checks that the others are
/// served meanwhile, and lets it go.
pub fn others_served_during<T>(rig: &Rig, method: &str, ask: impl FnOnce() -> T) -> T {
    let mut other = rig.client();
    let (_, shell) = other.create(rig);
    let mut watcher = rig.client();
    watcher.tail(&shell);

    let gate = Gate::close(rig, method);
    let asked = ask();
    gate.wait_for(1);
    other.call("engine.status", json!({}));
    assert_prints(&mut other, &shell, &mut watcher);
    assert_eq!(gate.holding(), 1, "{method} left the gate by itself");
    drop(gate);
    asked
}
