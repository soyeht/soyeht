//! The supervisor's log has a size limit, whatever started it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_platform::log::rotating::MAX_BYTES;
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

mod support;
use support::*;

/// Runs a supervisor on `folder` that cannot start, with a log that is already at its limit as its
/// standard error. Returns the path of that log.
fn fails_with_a_full_log(folder: &PathBuf) -> PathBuf {
    let logs = folder.join("logs");
    fs::create_dir_all(&logs).unwrap();
    let path = logs.join("ptyd.log");
    // Windows sets no length through a file that is open only to append.
    fs::File::create(&path).unwrap().set_len(MAX_BYTES).unwrap();
    let log = OpenOptions::new().append(true).open(&path).unwrap();
    let status = Daemon::command(folder).stderr(log).status().unwrap();
    assert!(!status.success());
    path
}

fn put_aside(log: &Path) -> PathBuf {
    log.with_file_name("ptyd.log.1")
}

#[test]
fn a_log_that_grew_too_long_is_put_aside_and_the_new_one_says_why_the_supervisor_ended() {
    let folder = soyeht_platform::testing::scratch_dir("ptyd");
    fs::write(folder.join("ptyd-registry.json"), "not a registry").unwrap();

    let path = fails_with_a_full_log(&folder);

    let aside = fs::metadata(put_aside(&path)).unwrap();
    assert!(aside.len() >= MAX_BYTES);
    let live = fs::read_to_string(&path).unwrap();
    assert!(live.contains("ptyd.startup_failed"), "{live:?}");
    assert!(live.contains("soyeht-ptyd: "), "{live:?}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_supervisor_that_finds_another_running_leaves_the_log_of_that_one_alone() {
    let (daemon, _socket) = Daemon::in_scratch_folder();

    let path = fails_with_a_full_log(&daemon.directory);

    assert!(!put_aside(&path).exists());
    let live = fs::read(&path).unwrap();
    assert!(live.len() as u64 > MAX_BYTES);
    let said = String::from_utf8_lossy(&live[MAX_BYTES as usize..]).into_owned();
    assert!(said.contains("ptyd.startup_failed"), "{said:?}");
}
