//! Telling the person's systemd manager that its unit files changed.

use crate::{Limits, run};
use soyeht_platform::log;
use std::{process::Command, time::Duration};

/// How long the manager is given to answer. A reload that takes longer is left to finish.
const DEADLINE: Duration = Duration::from_secs(30);
/// What is kept of the command's output: it prints nothing when it works.
const OUTPUT_BYTES: usize = 4 * 1024;

/// Has the person's systemd manager read its unit files again, after a program removed its own
/// (ADR 0121). On Linux only, and it never fails: a manager that cannot be asked, as when there
/// is no user bus, is logged.
pub fn reload_user_units() {
    if cfg!(target_os = "linux") {
        reload_with("systemctl");
    }
}

/// [`reload_user_units`] through `program`, so a test can stand in for `systemctl`. Says whether
/// the manager reloaded.
fn reload_with(program: &str) -> bool {
    let mut command = Command::new(program);
    command.args(["--user", "daemon-reload"]);
    let limits = Limits {
        timeout: DEADLINE,
        stdout_bytes: OUTPUT_BYTES,
        stderr_bytes: OUTPUT_BYTES,
    };
    match run(command, limits) {
        Ok(output) if output.success() => return true,
        Ok(_) => log::event("program.reload_failed", &[("kind", "refused")]),
        Err(error) => log::failure("program.reload_failed", &error),
    }
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::reload_with;

    #[test]
    fn a_manager_that_refuses_or_is_missing_is_not_a_reload() {
        assert!(reload_with("true"));
        assert!(!reload_with("false"));
        assert!(!reload_with("/nonexistent/next-systemctl"));
    }
}
