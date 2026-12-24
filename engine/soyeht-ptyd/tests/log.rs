//! The supervisor's log has a size limit, whatever started it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_platform::log::rotating::MAX_BYTES;
use std::fs::{self, OpenOptions};

mod support;
use support::*;

#[test]
fn a_log_that_grew_too_long_is_put_aside_and_the_supervisor_logs_on() {
    let (daemon, _socket) = Daemon::in_scratch_folder();
    let directory = daemon.directory.join("logs");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("ptyd.log");
    let mut opened = OpenOptions::new();
    let log = opened.create(true).append(true).open(&path).unwrap();
    log.set_len(MAX_BYTES).unwrap();

    // The folder already has a supervisor, so this one says that it cannot start.
    let status = Daemon::command(&daemon.directory)
        .stderr(log)
        .status()
        .unwrap();

    assert!(!status.success());
    let aside = fs::metadata(directory.join("ptyd.log.1")).unwrap();
    assert!(aside.len() >= MAX_BYTES);
    let live = fs::read_to_string(&path).unwrap();
    assert!(live.contains("descriptor_limit"), "{live:?}");
}
