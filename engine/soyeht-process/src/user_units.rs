//! How a program of the app ends: it tells the person's systemd manager when it took its own
//! unit files with it, and leaves with the status of the reason.

use crate::{Limits, run};
use soyeht_platform::{log, program::Stop};
use std::{process::Command, time::Duration};

/// How long the manager is given to answer. A reload that takes longer is left to finish.
const DEADLINE: Duration = Duration::from_secs(30);
/// What is kept of the command's output: it prints nothing when it works.
const OUTPUT_BYTES: usize = 4 * 1024;

/// The last thing a program does when it stops for `why`, and the status it leaves with. A
/// program whose file is gone removed its own units (ADR 0121), so the manager is told to read
/// its files again.
#[must_use]
pub fn leave(why: Stop) -> u8 {
    leave_with(why, reload_user_units)
}

/// [`leave`], reloading with `reload`, so that a test reaches no service manager.
fn leave_with(why: Stop, reload: impl FnOnce()) -> u8 {
    if why == Stop::ProgramGone {
        reload();
    }
    why.exit_status()
}

/// Has the person's systemd manager read its unit files again. On Linux only, and it never
/// fails: a manager that cannot be asked, as when there is no user bus, is logged.
fn reload_user_units() {
    if cfg!(target_os = "linux") {
        reload_with("systemctl");
    }
}

/// [`reload_user_units`] through `program`, so a test can stand in for `systemctl`. Says whether
/// the manager reloaded.
fn reload_with(program: &str) -> bool {
    let mut command = Command::new(program);
    command.args(["--user", "daemon-reload"]);
    match run(command, Limits::new(DEADLINE, OUTPUT_BYTES)) {
        Ok(output) if output.success() => return true,
        Ok(_) => log::event("program.reload_failed", &[("kind", "refused")]),
        Err(error) => log::failure("program.reload_failed", &error),
    }
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Stop, leave_with, reload_with};
    use soyeht_platform::program::GONE_EXIT_STATUS;

    #[test]
    fn a_program_that_was_asked_to_stop_reloads_nothing_and_leaves_with_success() {
        let mut reloads = 0;
        assert_eq!(leave_with(Stop::Asked, || reloads += 1), 0);
        assert_eq!(reloads, 0);
    }

    #[test]
    fn a_program_that_is_gone_reloads_and_leaves_with_the_status_the_units_name() {
        let mut reloads = 0;
        let status = leave_with(Stop::ProgramGone, || reloads += 1);
        assert_eq!((status, reloads), (GONE_EXIT_STATUS, 1));
    }

    #[test]
    fn a_manager_that_refuses_or_is_missing_is_not_a_reload() {
        assert!(reload_with("true"));
        assert!(!reload_with("false"));
        assert!(!reload_with("/nonexistent/next-systemctl"));
    }
}
