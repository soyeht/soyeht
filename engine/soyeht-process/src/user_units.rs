//! How a program of the app ends: it tells the person's systemd manager when it took its own
//! unit files with it, and leaves with the status of the reason. A program that is gone and whose
//! unit the manager has then forgotten leaves with success, so the unit is not listed as failed.

use crate::{Limits, run};
use soyeht_platform::{
    log,
    program::{Stop, unit},
};
use std::{process::Command, time::Duration};

/// How long the manager is given to answer. A reload that takes longer is left to finish.
const DEADLINE: Duration = Duration::from_secs(30);
/// What is kept of the command's output: it prints nothing when it works.
const OUTPUT_BYTES: usize = 4 * 1024;

/// The last thing a program does when it stops for `why`, and the status it leaves with. A
/// program whose file is gone removed its own units (ADR 0121), so the manager is told to read
/// its files again.
///
/// It leaves with success only when the manager then says it has no such unit as this program's.
/// A unit with no definition has no `Restart=` and no command to start, so nothing can start the
/// missing program again. Otherwise the status is the one the units name, which does not restart
/// it either.
#[must_use]
pub fn leave(why: Stop) -> u8 {
    leave_with(why, forgotten_by_the_manager)
}

/// [`leave`], with `forgotten` in place of the service manager, which a test does not reach.
fn leave_with(why: Stop, forgotten: impl FnOnce() -> bool) -> u8 {
    if why == Stop::ProgramGone && forgotten() {
        return Stop::Asked.exit_status();
    }
    why.exit_status()
}

/// Has the person's systemd manager read its unit files again, and says whether it then has no
/// definition of this program's unit. On Linux only, and it never fails: a manager that cannot be
/// asked, as when there is no user bus, is logged.
fn forgotten_by_the_manager() -> bool {
    cfg!(target_os = "linux")
        && reload_with("systemctl")
        && unit::own_unit().is_some_and(|name| unknown_to("systemctl", &name))
}

/// Whether the manager, asked through `program`, has no unit file for `name`.
fn unknown_to(program: &str, name: &str) -> bool {
    let mut command = Command::new(program);
    command.args(["--user", "show", "--property=LoadState", "--value", name]);
    match run(command, Limits::new(DEADLINE, OUTPUT_BYTES)) {
        Ok(output) => output.success() && not_found(&output.stdout),
        Err(error) => {
            log::failure("program.unit_state_unknown", &error);
            false
        }
    }
}

/// What `systemctl show` prints for the load state of a unit with no file.
fn not_found(state: &[u8]) -> bool {
    state.trim_ascii() == b"not-found"
}

/// Has the manager read its unit files again, through `program`, so a test can stand in for
/// `systemctl`. Says whether it did.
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
    use super::{Stop, leave_with, not_found, reload_with, unknown_to};
    use soyeht_platform::program::GONE_EXIT_STATUS;

    #[test]
    fn a_program_that_was_asked_to_stop_asks_nothing_and_leaves_with_success() {
        let mut asked = 0;
        let mut forgotten = || {
            asked += 1;
            false
        };
        assert_eq!(leave_with(Stop::Asked, &mut forgotten), 0);
        let replaced = leave_with(Stop::ProgramReplaced, &mut forgotten);
        assert_ne!(replaced, 0);
        assert_ne!(replaced, GONE_EXIT_STATUS);
        assert_eq!(asked, 0);
    }

    #[test]
    fn a_program_that_is_gone_leaves_with_success_only_when_its_unit_is_forgotten() {
        assert_eq!(leave_with(Stop::ProgramGone, || true), 0);
        assert_eq!(leave_with(Stop::ProgramGone, || false), GONE_EXIT_STATUS);
        // A manager that cannot be asked, or says anything but that, has not forgotten it.
        assert!(not_found(b"not-found\n"));
        assert!(!not_found(b"loaded\n") && !not_found(b""));
        for program in ["true", "false", "/nonexistent/next-systemctl"] {
            assert!(!unknown_to(program, "soyeht-next-proof.service"));
        }
    }

    #[test]
    fn a_manager_that_refuses_or_is_missing_is_not_a_reload() {
        assert!(reload_with("true"));
        assert!(!reload_with("false"));
        assert!(!reload_with("/nonexistent/next-systemctl"));
    }
}
