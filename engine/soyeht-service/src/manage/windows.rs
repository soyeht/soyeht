//! Task Scheduler: a per-user task that runs at logon, driven with `schtasks`.
//!
//! `schtasks /Create /XML` takes the whole definition from a file, so the task has exactly the
//! settings the renderer wrote. The copy of that file stays in the data directory as the record
//! of what was registered. Whether a task runs is asked of PowerShell, since the column
//! `schtasks` prints is translated to the language of the system.

use super::{Install, Manager, path_text, remove_definition, with_definition};
use crate::{
    commands::Commands,
    error::{Error, Result},
    host,
    render::{encode_task_file, xml_unescape},
    system::Component,
};
use soyeht_platform::fs::ensure_private_dir;

const SCHTASKS: &str = "schtasks";
const POWERSHELL: &str = "powershell.exe";

impl<C: Commands> Manager<'_, C> {
    fn task_exists(&self, component: Component) -> Result<bool> {
        let name = self.name(component);
        Ok(self.ask(SCHTASKS, &["/Query", "/TN", name])?.success)
    }

    /// Whether the task runs now. The script prints one of two words; anything else is a scheduler
    /// or a PowerShell that did not answer, which says nothing about the task.
    fn task_runs(&self, component: Component) -> Result<bool> {
        // The names of a profile are letters, digits and dots (the generator checks), so they
        // need no quoting inside the single quotes.
        let script = format!(
            "$ErrorActionPreference = 'Stop'; if ((Get-ScheduledTask -TaskName '{}').State -eq 'Running') {{ 'running' }} else {{ 'stopped' }}",
            self.name(component)
        );
        let arguments = ["-NoProfile", "-NonInteractive", "-Command", &script];
        // One that could not be run, or ran too long, did not answer either.
        let output = self
            .ask(POWERSHELL, &arguments)
            .map_err(|error| Error::ManagerUnreachable(error.to_string()))?;
        match output.stdout.trim() {
            "running" => Ok(true),
            "stopped" => Ok(false),
            _ => Err(Error::ManagerUnreachable(output.stderr)),
        }
    }

    /// Whether the task is known to run. An install and an uninstall go on without the answer: a
    /// task that runs is not started twice (one instance), and a deleted one no longer runs.
    fn task_known_to_run(&self, component: Component) -> bool {
        matches!(self.task_runs(component), Ok(true))
    }

    fn task_end(&self, component: Component) -> Result<()> {
        let name = self.name(component);
        self.require("schtasks end", SCHTASKS, &["/End", "/TN", name])
    }

    /// Runs the task now.
    fn task_run(&self, component: Component) -> Result<()> {
        let name = self.name(component);
        self.require("schtasks run", SCHTASKS, &["/Run", "/TN", name])
    }

    pub(super) fn task_install(&self, component: Component, install: &Install) -> Result<()> {
        let file = self.file(component);
        if let Some(folder) = file.parent() {
            ensure_private_dir(folder)?;
        }
        let bytes = encode_task_file(install.text);
        with_definition(&file, &bytes, || {
            // `/F` replaces a task of the same name, and leaves its running instance alone.
            let name = self.name(component);
            let arguments = ["/Create", "/TN", name, "/XML", path_text(&file)?, "/F"];
            self.require("schtasks create", SCHTASKS, &arguments)
        })?;
        if !install.start || self.task_known_to_run(component) {
            Ok(())
        } else {
            self.task_run(component)
        }
    }

    pub(super) fn task_start(&self, component: Component) -> Result<()> {
        if !self.task_exists(component)? {
            return Err(Error::NotRegistered);
        }
        self.require_startable(component, task_programs)?;
        self.task_run(component)
    }

    pub(super) fn task_stop(&self, component: Component) -> Result<()> {
        if !self.task_exists(component)? {
            return Ok(());
        }
        match self.task_runs(component) {
            Ok(true) => self.task_end(component)?,
            // A program that the window started is not the task's, so it is not waited for.
            Ok(false) => return Ok(()),
            // Nobody says whether it runs, so it is ended all the same. The scheduler refuses to
            // end a task that does not run: a failure only when the program is still there.
            Err(unknown) => match self.task_end(component) {
                // ignored: why it refused; that nobody says whether the task runs explains more
                Err(_) if self.program_runs(component)? => return Err(unknown),
                _ => {}
            },
        }
        // `/End` returns before the program is gone, and with it its singleton lock.
        if !self.wait_for_end(component)? {
            return Err(Error::StillRunning);
        }
        Ok(())
    }

    pub(super) fn task_uninstall(&self, component: Component) -> Result<()> {
        let mut first = Ok(());
        if self.task_exists(component)? {
            if self.task_known_to_run(component) {
                first = first.and(self.task_end(component));
            }
            let name = self.name(component);
            let deleted =
                self.require("schtasks delete", SCHTASKS, &["/Delete", "/TN", name, "/F"]);
            first = first.and(deleted);
        }
        let removed = remove_definition(&self.file(component));
        first.and(removed)
    }

    /// `(registered, running)`: registered when the scheduler has the task.
    pub(super) fn task_status(&self, component: Component) -> Result<(bool, bool)> {
        if self.task_exists(component)? {
            Ok((true, self.task_runs(component)?))
        } else {
            Ok((false, false))
        }
    }
}

/// The programs a Task Scheduler XML starts: `<Command>` (the service host) and the program
/// after `--` in `<Arguments>`.
fn task_programs(xml: &str) -> Vec<String> {
    let mut programs = Vec::new();
    if let Some(command) = xml_element(xml, "Command") {
        programs.push(command);
    }
    if let Some(arguments) = xml_element(xml, "Arguments") {
        let mut words = split_command_line(&arguments).into_iter();
        while let Some(word) = words.next() {
            if word == host::LOG_OPTION {
                words.next();
            } else if word == host::PROGRAM_SEPARATOR {
                if let Some(program) = words.next() {
                    programs.push(program);
                }
                break;
            }
        }
    }
    programs
}

fn xml_element(xml: &str, tag: &str) -> Option<String> {
    let (_, after) = xml.split_once(&format!("<{tag}>"))?;
    let (value, _) = after.split_once(&format!("</{tag}>"))?;
    Some(xml_unescape(value))
}

/// Splits a Windows command line into arguments, the inverse of `command_line_word`.
fn split_command_line(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut in_quotes = false;
    let mut backslashes = 0usize;
    for character in line.chars() {
        match character {
            '\\' => {
                in_word = true;
                backslashes += 1;
            }
            '"' => {
                in_word = true;
                current.push_str(&"\\".repeat(backslashes / 2));
                if !backslashes.is_multiple_of(2) {
                    current.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
                backslashes = 0;
            }
            ' ' | '\t' if !in_quotes => {
                current.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            other => {
                in_word = true;
                current.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                current.push(other);
            }
        }
    }
    current.push_str(&"\\".repeat(backslashes));
    if in_word {
        words.push(current);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::task_programs;
    use crate::{definition::sample, render::render, system::System};

    #[test]
    fn the_host_and_target_program_are_read_back_from_the_task_xml() {
        let mut definition = sample("Soyeht.Next.Test.Engine");
        definition.program = r"C:\Program Files\A & B <next>\soyeht-service-host.exe".into();
        definition.arguments = vec![
            "--log".into(),
            r"C:\Users\A B\logs\engine.log".into(),
            "--".into(),
            r"C:\Program Files\A & B <next>\soyeht-engine.exe".into(),
            "--profile".into(),
            "prod".into(),
        ];
        definition.environment.clear();
        definition.app = None;
        let xml = render(System::Windows, &definition).unwrap();
        assert_eq!(
            task_programs(&xml),
            [
                r"C:\Program Files\A & B <next>\soyeht-service-host.exe",
                r"C:\Program Files\A & B <next>\soyeht-engine.exe",
            ]
        );
    }
}
