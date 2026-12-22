//! `soyeht service status` in a shell that cannot reach the user manager (contract 13, section 3).
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_platform::testing::scratch_dir;
use soyeht_protocol::profile::DEV;

mod support;
use support::{start_in, tools};

#[test]
fn a_status_nobody_answers_is_an_error_and_not_a_service_that_is_off() {
    let root = scratch_dir("next-status");
    let home = root.join("home");
    let units = home.join(".config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    for unit in [DEV.engine_systemd_unit, DEV.ptyd_systemd_unit] {
        std::fs::write(units.join(unit), "").unwrap();
    }
    let data = root.join("d-next");
    let status = ["service", "status"];

    let silent = tools(&root, "*) echo 'Failed to connect to bus' >&2; exit 1;;");
    let output = start_in(&home, &silent, &data, &status);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        said.contains("does not answer") && said.contains("Failed to connect to bus"),
        "{said}"
    );

    let off = tools(&root, "*) echo disabled; exit 1;;");
    let output = start_in(&home, &off, &data, &status);
    assert!(output.status.success());
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(
        said.contains("registered") && !said.contains("true"),
        "{said}"
    );
    std::fs::remove_dir_all(root).unwrap();
}
