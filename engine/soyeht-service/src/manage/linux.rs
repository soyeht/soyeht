//! systemd: a user unit in `~/.config/systemd/user`, driven with `systemctl --user`.
//!
//! `enable` links the unit into the user's `default.target`, which the user's manager starts at
//! login (and, with lingering enabled by the person, at boot).

use super::{Install, Manager, remove_definition, write_definition};
use crate::{
    commands::Commands,
    error::{Error, Result},
    system::Component,
};
use std::path::PathBuf;

const SYSTEMCTL: &str = "systemctl";
/// The line of a unit that makes systemd skip it, without a failure, when the program is gone.
const CONDITION: &str = "ConditionPathExists=";

impl<C: Commands> Manager<'_, C> {
    /// A `systemctl --user` command that must succeed.
    fn systemd_do(&self, step: &'static str, arguments: &[&str]) -> Result<()> {
        let mut all = vec!["--user"];
        all.extend_from_slice(arguments);
        self.require(step, SYSTEMCTL, &all)
    }

    /// Whether a `systemctl --user` question about the unit has the answer yes. A no is a failure
    /// that prints the unit's state (`disabled`, `inactive`); a failure that prints no state is a
    /// manager that was not reached (a shell without `XDG_RUNTIME_DIR`, a system without systemd),
    /// which says nothing about the unit.
    fn systemd_says(&self, question: &str, component: Component) -> Result<bool> {
        let unit = self.name(component);
        let output = self.ask(SYSTEMCTL, &["--user", question, unit])?;
        if !output.success && output.stdout.trim().is_empty() {
            return Err(Error::ManagerUnreachable(output.stderr));
        }
        Ok(output.success)
    }

    /// Why the person's manager does not answer at all, or `None` when it does.
    pub(super) fn systemd_silence(&self) -> Option<String> {
        match self.ask(SYSTEMCTL, &["--user", "show-environment"]) {
            Ok(output) if output.success => None,
            Ok(output) => Some(output.stderr),
            // A tool that cannot run is a manager that cannot be asked.
            Err(error) => Some(error.to_string()),
        }
    }

    pub(super) fn systemd_install(&self, component: Component, install: &Install) -> Result<()> {
        write_definition(&self.file(component), install.text.as_bytes())?;
        self.systemd_do("systemctl daemon-reload", &["daemon-reload"])?;
        // `--now` starts a unit that is not running and leaves one that is; without it the unit
        // is only enabled, for a program that already runs.
        let unit = self.name(component);
        let arguments: &[&str] = if install.start {
            &["enable", "--now", unit]
        } else {
            &["enable", unit]
        };
        self.systemd_do("systemctl enable", arguments)
    }

    pub(super) fn systemd_start(&self, component: Component) -> Result<()> {
        self.require_startable(component, unit_program)?;
        self.systemd_do("systemctl start", &["start", self.name(component)])
    }

    pub(super) fn systemd_stop(&self, component: Component) -> Result<()> {
        if !self.file(component).is_file() {
            return Ok(());
        }
        self.systemd_do("systemctl stop", &["stop", self.name(component)])
    }

    /// Unregisters the unit. With `unseen`, a manager that cannot be reached: nobody is asked,
    /// and the unit's file and its link are removed here, for the manager to find gone when it
    /// next starts.
    pub(super) fn systemd_uninstall(&self, component: Component, unseen: bool) -> Result<()> {
        let file = self.file(component);
        if unseen {
            remove_definition(&self.wants_link(component))?;
            return remove_definition(&file);
        }
        if file.is_file() {
            let unit = self.name(component);
            self.systemd_do("systemctl disable", &["disable", "--now", unit])?;
        }
        remove_definition(&file)?;
        self.systemd_do("systemctl daemon-reload", &["daemon-reload"])
    }

    /// The link by which `systemctl enable` has the person's manager start the unit at login.
    fn wants_link(&self, component: Component) -> PathBuf {
        let unit = self.name(component);
        self.file(component)
            .with_file_name("default.target.wants")
            .join(unit)
    }

    /// `(registered, running)`: registered when the unit's file is in place and enabled.
    pub(super) fn systemd_status(&self, component: Component) -> Result<(bool, bool)> {
        let present = self.file(component).is_file();
        Ok((
            present && self.systemd_says("is-enabled", component)?,
            present && self.systemd_says("is-active", component)?,
        ))
    }
}

/// The program a unit's `ConditionPathExists=` line names, with the `%%` of the file read back
/// as `%`.
fn unit_program(unit: &str) -> Option<String> {
    unit.lines()
        .find_map(|line| line.strip_prefix(CONDITION))
        .map(|program| program.replace("%%", "%"))
}

#[cfg(test)]
mod tests {
    use super::unit_program;

    #[test]
    fn the_program_is_read_back_from_the_condition_line() {
        let unit =
            "[Unit]\nDescription=x\nConditionPathExists=/opt/50%%/soyeht-engine\n\n[Service]\n";
        assert_eq!(
            unit_program(unit).as_deref(),
            Some("/opt/50%/soyeht-engine")
        );
        assert_eq!(unit_program("[Unit]\nDescription=x\n"), None);
    }
}
