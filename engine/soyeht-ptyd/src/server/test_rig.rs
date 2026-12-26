//! A supervisor's state with one process in it, for the tests of what the requests do to it.

use super::{Live, OutputState, State};
use crate::{
    child::Child,
    pty::Resizer,
    registry::Registry,
    retention::Retention,
    wire::{Instance, ProcessKind, Spawn},
};
use std::{
    fs::File,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// A state that holds the process `one`, which sleeps, takes its input in `input` and has the
/// terminal `resizer`; and the state's folder, which the test removes.
pub(super) fn state_with_one_process(input: File, resizer: Option<Resizer>) -> (State, PathBuf) {
    let directory = std::env::temp_dir().join(format!("soyeht-state-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let spawn = Spawn {
        instance_key: "key".into(),
        generation: 1,
        kind: ProcessKind::Pty,
        cwd: "/".into(),
        argv: vec!["sleep".into()],
        env: Default::default(),
        cols: 80,
        rows: 24,
    };
    let instance = Instance {
        instance_id: "one".into(),
        supervisor_id: "s".into(),
        spawn,
        pid: 1,
        closed: false,
        exit_code: None,
    };
    let sleeper = Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .unwrap();
    let live = Live {
        master: Mutex::new(input),
        resizer,
        child: Mutex::new(Child::new(sleeper)),
        output: Mutex::new(OutputState {
            retention: Retention::new(1024).unwrap(),
            pending: None,
            told: false,
        }),
        guard: None,
        exited: AtomicBool::new(false),
        read_done: AtomicBool::new(false),
        instance_id: "one".into(),
        watchers: Arc::default(),
        exit_announced: AtomicBool::new(false),
        foreground_unreadable: AtomicBool::new(false),
        held: Arc::default(),
    };
    let registry = Registry {
        version: 1,
        engine_generation: 0,
        supervisor_generation: 1,
        instances: [("key".to_owned(), instance)].into(),
    };
    let mut state = State::new(directory.clone(), registry);
    state.live = [("one".to_owned(), Arc::new(live))].into();
    (state, directory)
}
