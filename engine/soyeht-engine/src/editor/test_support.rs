//! One open editor file over `EditorFixture`, for request-level tests, and a gate to hold the work
//! of a job at.

use crate::{editor::test_fixture::EditorFixture, test_panes::GATE_HANG};
use serde_json::{Value, json};
use soyeht_platform::testing::load_scaled;
use std::{
    ops::{Deref, DerefMut},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) struct Fixture {
    base: EditorFixture,
    pub file_id: String,
}

impl Deref for Fixture {
    type Target = EditorFixture;
    fn deref(&self) -> &EditorFixture {
        &self.base
    }
}

impl DerefMut for Fixture {
    fn deref_mut(&mut self) -> &mut EditorFixture {
        &mut self.base
    }
}

impl Fixture {
    pub async fn open(text: &str) -> Self {
        let mut base = EditorFixture::new(&[("main.rs", text)]).await;
        let file_id = base.open("main.rs", false)["file"]["fileId"]
            .as_str()
            .unwrap()
            .to_owned();
        Self { base, file_id }
    }

    pub fn read(&mut self) -> Value {
        let file_id = self.file_id.clone();
        self.base.read(&file_id)
    }

    pub fn revision(&mut self) -> String {
        self.read()["file"]["revision"].as_str().unwrap().to_owned()
    }

    pub fn text(&mut self) -> String {
        let file_id = self.file_id.clone();
        self.base.text(&file_id)
    }

    pub fn type_at(&mut self, now_ms: i64, line: u32, column: u32, text: &str) {
        self.base.at(now_ms);
        let file_id = self.file_id.clone();
        self.base.type_at(&file_id, line, column, text);
    }

    pub fn replay(&mut self, method: &str, key: &str) -> Value {
        let revision = self.revision();
        let file_id = self.file_id.clone();
        self.call(
            method,
            json!({"fileId":file_id,"baseRevision":revision,"idempotencyKey":key}),
        )
    }
}

/// A point the work of a job can be held at, as a slow disk holds it.
#[derive(Default)]
pub(super) struct Gate {
    armed: AtomicBool,
    denied: AtomicBool,
    entered: AtomicUsize,
    /// Set when an operation stopped waiting for `release`: see there.
    gave_up: AtomicBool,
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    /// Makes the operations that reach the gate fail, as a disk that refuses the write.
    pub fn deny(&self) {
        self.denied.store(true, Ordering::SeqCst);
    }

    pub fn is_denied(&self) -> bool {
        self.denied.load(Ordering::SeqCst)
    }

    pub fn pass(&self) {
        if !self.armed.load(Ordering::SeqCst) {
            return;
        }
        self.entered.fetch_add(1, Ordering::SeqCst);
        let open = self.open.lock().unwrap();
        // A test that fails must not leave the worker waiting for good.
        let (_open, waited) = self
            .changed
            .wait_timeout_while(open, GATE_HANG, |open| !*open)
            .unwrap();
        if waited.timed_out() {
            self.gave_up.store(true, Ordering::SeqCst);
        }
    }

    /// Lets the work go on. It fails when an operation gave up waiting: something waited for the
    /// held work before the test could get here to let it go.
    pub fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
        assert!(
            !self.gave_up(),
            "hung: a call waited at the held work until it gave up"
        );
    }

    /// Whether an operation stopped waiting for `release`.
    pub fn gave_up(&self) -> bool {
        self.gave_up.load(Ordering::SeqCst)
    }

    /// Holds the next operation again, after a `release`.
    pub fn hold_again(&self) {
        *self.open.lock().unwrap() = false;
    }

    pub fn wait_for_visitors(&self, count: usize) {
        let deadline = Instant::now() + load_scaled(Duration::from_secs(5));
        while self.entered.load(Ordering::SeqCst) < count {
            assert!(Instant::now() < deadline, "no work reached the gate");
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn visitors(&self) -> usize {
        self.entered.load(Ordering::SeqCst)
    }
}
