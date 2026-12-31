//! Registering, starting, stopping and removing the service, and asking about it.
//!
//! A [`Manager`] works for one [`Layout`]. Each system has its own file in this folder with the
//! sequence of its tool's commands; the manager only decides which components and in what
//! order. Everything that reaches the system goes through [`Commands`], and the files it writes
//! go to the places the layout names, so a test points both at a temporary folder and a fake.

mod linux;
mod macos;
mod windows;

use crate::{
    commands::{CommandOutput, Commands, require},
    error::{Error, Result},
    layout::Layout,
    policy,
    render::{decode_task_file, encode_task_file, render},
    system::{Component, System},
};
use soyeht_platform::fs::{
    FileLock, OpenOptionsPrivateExt as _, WriteMode, ensure_private_dir, set_private_file,
    try_lock_file, write_atomic,
};
use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// How long a program that was asked to end is given before it is reported as still running.
const END_WAIT: Duration = Duration::from_secs(10);
/// How often the lock of a program that was asked to end is looked at.
const END_POLL: Duration = Duration::from_millis(100);
/// How long a program that a manager might start again is given to take its lock.
const RESTART_WAIT: Duration = Duration::from_secs(3 * policy::RESTART_DELAY_SECONDS as u64);

/// What the system says about one component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub component: Component,
    /// The name the system knows it by.
    pub name: &'static str,
    /// The system will start it at login: its definition is in place.
    pub registered: bool,
    /// It is running now.
    pub running: bool,
}

/// The service of one profile on one system.
pub struct Manager<'a, C: Commands> {
    layout: &'a Layout,
    commands: &'a C,
}

/// What the system files of this folder ask of a manager.
impl<C: Commands> Manager<'_, C> {
    /// Before a start: fails with `NotRegistered` when there is no definition, and with
    /// `ProgramMissing` when any program the definition starts (as `read_programs` finds them in
    /// the text) is no longer there. A start that would run nothing must not say it worked:
    /// systemd skips such a unit, launchd does not run such an agent, and Task Scheduler reports
    /// success without starting it.
    fn require_startable(
        &self,
        component: Component,
        read_programs: fn(&str) -> Vec<String>,
    ) -> Result<()> {
        let file = self.file(component);
        if !file.is_file() {
            return Err(Error::NotRegistered);
        }
        let text = match self.layout.system {
            System::Windows => decode_task_file(&fs::read(&file)?)?,
            System::Macos | System::Linux => fs::read_to_string(&file)?,
        };
        if let Some(program) = read_programs(&text)
            .into_iter()
            .find(|program| !Path::new(program).is_file())
        {
            return Err(Error::ProgramMissing(program));
        }
        Ok(())
    }

    /// The name the system knows `component` by.
    fn name(&self, component: Component) -> &'static str {
        self.layout.name(component)
    }

    /// The file that holds the definition of `component`.
    fn file(&self, component: Component) -> PathBuf {
        self.layout.definition_file(component)
    }

    /// Runs a command and returns what it printed, whether or not it succeeded.
    fn ask(&self, program: &str, arguments: &[&str]) -> Result<CommandOutput> {
        self.commands.run(program, arguments)
    }

    /// Runs a command that must succeed; `step` names it in the error.
    fn require(&self, step: &'static str, program: &str, arguments: &[&str]) -> Result<()> {
        require(self.commands, step, program, arguments).map(drop)
    }
}

/// What `install` hands to a system's registration: the definition, and whether to start the
/// program (it is not, when one already runs).
pub(crate) struct Install<'t> {
    pub(crate) text: &'t str,
    pub(crate) start: bool,
}

impl<'a, C: Commands> Manager<'a, C> {
    pub fn new(layout: &'a Layout, commands: &'a C) -> Self {
        Self { layout, commands }
    }

    /// Writes the definition of each component in `components` (programs found in `programs`),
    /// registers it with the system and starts it, the supervisor first. A component whose program
    /// already runs is registered and not started, whoever started that program (the app starts
    /// its own when nothing is registered): a second instance would fail on the program's lock
    /// and be restarted for ever, so the logon trigger starts it the next time. A definition that is
    /// already registered and running is rewritten and left running: the new text applies when
    /// the system next loads it (after `stop` and `start`, or at the next login), so a person's
    /// terminals are not ended by an installer that only repairs the registration. A launchd
    /// agent that is loaded but not running is loaded again, since nothing is lost. Nothing is
    /// written when a definition is refused or a program is missing.
    pub fn install(&self, programs: &Path, components: &[Component]) -> Result<()> {
        let mut texts = Vec::new();
        for component in ordered(components) {
            let definition = self.layout.definition(component, programs)?;
            // A service whose program is missing would be restarted, and fail, for ever.
            if let Some(missing) = definition
                .files
                .iter()
                .find(|file| !Path::new(file).is_file())
            {
                return Err(Error::ProgramMissing(missing.clone()));
            }
            texts.push((component, render(self.layout.system, &definition)?));
        }
        self.prepare_folders(texts.iter().map(|(component, _)| *component))?;
        // A registration written again is a new start: a window opened before the last uninstall
        // may start the programs again.
        if let Err(error) = soyeht_platform::fs::clear_uninstalled(&self.layout.data) {
            soyeht_platform::log::failure("service.uninstall_marker_failed", &error);
        }
        self.start_implied_supervisor(components)?;
        for (component, text) in texts {
            let install = Install {
                text: &text,
                start: !self.program_runs(component)?,
            };
            match self.layout.system {
                System::Macos => self.launchd_install(component, &install)?,
                System::Linux => self.systemd_install(component, &install)?,
                System::Windows => self.task_install(component, &install)?,
            }
        }
        Ok(())
    }

    /// Whether a program of `component` runs now, found by the singleton lock it holds in the
    /// data directory (the same file the engine and the supervisor lock), not by asking the
    /// service manager: the window starts its own.
    fn program_runs(&self, component: Component) -> Result<bool> {
        Ok(soyeht_platform::fs::singleton_held(
            &self.layout.data,
            component.lock(),
        )?)
    }

    /// Stops each component and removes its registration and definition, the engine first, then
    /// ends the program of a component that still runs: the one the window started, which no
    /// registration covers ([`Self::end_running`]). The data, the database and the logs stay.
    ///
    /// An uninstall is first recorded in the data directory, so that a window that is open does
    /// not start the programs again when it finds them gone. An uninstall that failed takes the
    /// record back: a program it left, or that its registration starts again, is not to run
    /// under one.
    ///
    /// A person's systemd manager that cannot be reached does not stop it (contract 13, section
    /// 7): the units' files and links are removed here, and the answer is true when there were
    /// any, so the caller can say that the manager drops them when it next starts. A program one
    /// that runs unreached starts again is reported.
    ///
    /// Every component is tried, whatever happens to the one before it, both to unregister it and
    /// to end its program, so that one that fails (a process of another account, one that is
    /// exiting, a service manager that refuses) does not leave the other registered.
    ///
    /// # Errors
    /// The first failure, after every component was tried: [`Error::StillRunning`] when a program
    /// could not be ended, or what the system said. The services are unregistered by then.
    pub fn uninstall(&self, components: &[Component]) -> Result<bool> {
        let unseen = self.layout.system == System::Linux && self.systemd_silence().is_some();
        let unseen_units = unseen && self.has_definition(components);
        if let Err(error) = soyeht_platform::fs::mark_uninstalled(&self.layout.data) {
            // Not fatal: the programs are ended all the same, and an open window may start them
            // again.
            soyeht_platform::log::failure("service.uninstall_marker_failed", &error);
        }
        let mut deferred = None;
        let mut ended_any = false;
        for component in ordered(components).into_iter().rev() {
            let unregistered = match self.layout.system {
                System::Macos => self.launchd_uninstall(component),
                System::Linux => self.systemd_uninstall(component, unseen),
                System::Windows => self.task_uninstall(component),
            };
            // A registration that cannot be removed still leaves the program to end, and the
            // other component to unregister.
            let ended = self.end_running(component).map(|ended| ended_any |= ended);
            for failure in [unregistered, ended] {
                if let Err(error) = failure {
                    deferred.get_or_insert(error);
                }
            }
        }
        // One that was between two starts was not ended here, so all are looked at.
        if unseen
            && (unseen_units || ended_any)
            && let Err(error) = self.stayed_down(components)
        {
            deferred.get_or_insert(error);
        }
        // The task is gone, so nothing starts the engine again to put the system's settings
        // right: it is done here, whatever else failed.
        if let Err(error) = self.put_power_back(components) {
            deferred.get_or_insert(error);
        }
        if deferred.is_some()
            && let Err(error) = soyeht_platform::fs::clear_uninstalled(&self.layout.data)
        {
            soyeht_platform::log::failure("service.uninstall_marker_failed", &error);
        }
        deferred.map_or(Ok(unseen_units), Err)
    }

    /// Whether the definition of one of `components` is in place.
    fn has_definition(&self, components: &[Component]) -> bool {
        components
            .iter()
            .any(|component| self.file(*component).is_file())
    }

    /// A manager that could not be told may still run, with the units loaded, and starts a
    /// program that ended again after [`policy::RESTART_DELAY_SECONDS`]: given long enough to, a
    /// program that holds its lock is reported.
    fn stayed_down(&self, components: &[Component]) -> Result<()> {
        self.commands.pause(RESTART_WAIT);
        for component in components {
            if self.program_runs(*component)? {
                return Err(Error::StillRunning);
            }
        }
        Ok(())
    }

    /// Fails, before anything changes, when a unit of `components` is there and the person's
    /// systemd manager does not answer, as from a shell with no user bus. For a command that runs
    /// inside Soyeht, which needs the manager to hand its work to a run outside what it ends.
    /// Linux only; the other systems' tools need nothing from the shell.
    pub fn require_manager(&self, components: &[Component]) -> Result<()> {
        if self.layout.system != System::Linux || !self.has_definition(components) {
            return Ok(());
        }
        self.systemd_silence()
            .map_or(Ok(()), |detail| Err(Error::ManagerUnreachable(detail)))
    }

    /// Ends the program of `component` when one still runs, after its registration is gone: a
    /// copy the window started detached, which neither the service manager nor the registration
    /// knows. The program is found by the singleton lock it holds, which names its process
    /// (`soyeht_platform::fs::singleton_process`), asked to end, and waited for up to
    /// [`END_WAIT`] so the engine has stopped before the supervisor is asked.
    ///
    /// # Errors
    /// [`Error::StillRunning`] when the program still holds its lock after the wait, or holds it
    /// without a process to ask (a program of an older build, which wrote none); the system's
    /// error when the process cannot be asked (another account's, or one that is exiting).
    fn end_running(&self, component: Component) -> Result<bool> {
        if !self.program_runs(component)? {
            return Ok(false);
        }
        let Some(process) =
            soyeht_platform::fs::singleton_process(&self.layout.data, component.lock())?
        else {
            // Held, and no id to ask: it ended in between, or it never wrote one.
            return if self.program_runs(component)? {
                Err(Error::StillRunning)
            } else {
                Ok(false)
            };
        };
        match self.commands.terminate(process) {
            Ok(()) => {}
            // Ended between the lock and the request.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        soyeht_platform::log::event("service.program_ended", &[("component", component.name())]);
        if !self.wait_for_end(component)? {
            return Err(Error::StillRunning);
        }
        Ok(true)
    }

    /// Waits up to [`END_WAIT`] for `component` to let go of its singleton lock. Returns `true`
    /// when the lock is free.
    fn wait_for_end(&self, component: Component) -> Result<bool> {
        let mut waited = Duration::ZERO;
        while self.program_runs(component)? {
            if waited >= END_WAIT {
                return Ok(false);
            }
            self.commands.pause(END_POLL);
            waited += END_POLL;
        }
        Ok(true)
    }

    /// Starts each registered component, the supervisor first. A component that already runs is
    /// left alone: the service manager says so, or its program holds the singleton lock, as the
    /// one the window started does (`install` asks the lock for the same reason). A second copy
    /// would fail on the lock and be restarted every second.
    ///
    /// On Linux the engine's unit only starts `After=` the supervisor's and does not pull it in
    /// (`Wants=` would start it beside one the window started, ADR 0136), so a start of the engine
    /// alone starts the supervisor first when it is registered, idle and its lock is free.
    pub fn start(&self, components: &[Component]) -> Result<()> {
        self.start_implied_supervisor(components)?;
        for component in ordered(components) {
            let running = match self.status(component) {
                // The question is not the start: the task is run without the answer (it exists,
                // or `task_status` would have answered `registered: false`), and one that runs is
                // not started twice. On the other systems the tool that did not answer is the one
                // that would start it.
                Err(Error::ManagerUnreachable(_)) if self.layout.system == System::Windows => false,
                Ok(status) if !status.registered => return Err(Error::NotRegistered),
                Ok(status) => status.running,
                Err(error) => return Err(error),
            };
            if running || self.program_runs(component)? {
                continue;
            }
            match self.layout.system {
                System::Macos => self.launchd_start(component)?,
                System::Linux => self.systemd_start(component)?,
                System::Windows => self.task_start(component)?,
            }
        }
        Ok(())
    }

    /// The supervisor an engine-only start or install needs on Linux, where the engine's unit does
    /// not pull it in: started when it is registered, not running and its lock is free. A
    /// supervisor that is not registered is not an error: the engine reconnects when one appears.
    fn start_implied_supervisor(&self, components: &[Component]) -> Result<()> {
        if self.layout.system != System::Linux
            || !components.contains(&Component::Engine)
            || components.contains(&Component::Ptyd)
        {
            return Ok(());
        }
        let status = self.status(Component::Ptyd)?;
        if !status.registered || status.running {
            return Ok(());
        }
        self.systemd_start(Component::Ptyd)
    }

    /// Stops each component that runs, the engine first, and leaves it registered where the
    /// system allows: Linux and Windows start it again at the next login, and on the Mac it is
    /// loaded again at the next login too. An engine that held the wake lock does not let go of
    /// it when the system ends it (Task Scheduler ends the process), so once it is gone what it
    /// changed in the system's settings is put back.
    pub fn stop(&self, components: &[Component]) -> Result<()> {
        let stopped = ordered(components)
            .into_iter()
            .rev()
            .try_for_each(|component| {
                match self.layout.system {
                    System::Macos => self.launchd_stop(component)?,
                    System::Linux => self.systemd_stop(component)?,
                    System::Windows => self.task_stop(component)?,
                }
                self.end_running(component).map(drop)
            });
        let power = self.put_power_back(components);
        stopped.and(power)
    }

    /// Puts back what the wake lock changed in the system, when the engine is among
    /// `components` and no longer runs: an engine that still runs holds the lock and would not
    /// know that its change was undone. The engine's singleton lock is held while it is done, so
    /// that an engine a window starts meanwhile (ADR 0102) finds the lock taken and exits, and
    /// cannot take the settings over before they are put right; the window starts it again.
    fn put_power_back(&self, components: &[Component]) -> Result<()> {
        if !components.contains(&Component::Engine) {
            return Ok(());
        }
        let path = self.layout.data.join(Component::Engine.lock());
        // An engine that never ran here has no lock file, and left nothing to put back.
        let lock = match OpenOptions::new()
            .read(true)
            .write(true)
            .open_no_follow(&path)
        {
            Ok(lock) => Some(lock),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if let Some(lock) = &lock
            && try_lock_file(lock)? == FileLock::Held
        {
            return Ok(());
        }
        self.commands.put_power_back(&self.layout.data);
        drop(lock);
        Ok(())
    }

    /// Whether the definition on disk is the one `install` would write for programs found in
    /// `programs`: the same bytes. A caller that can be moved (the Mac app) asks this before it
    /// installs, so a registration that is right is left alone, and one that a person stopped
    /// with `stop` is not started again.
    pub fn is_current(&self, programs: &Path, component: Component) -> Result<bool> {
        let definition = self.layout.definition(component, programs)?;
        let wanted = file_bytes(
            self.layout.system,
            &render(self.layout.system, &definition)?,
        );
        match fs::read(self.file(component)) {
            Ok(found) => Ok(found == wanted),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub fn status(&self, component: Component) -> Result<Status> {
        let (registered, running) = match self.layout.system {
            System::Macos => self.launchd_status(component)?,
            System::Linux => self.systemd_status(component)?,
            System::Windows => self.task_status(component)?,
        };
        Ok(Status {
            component,
            name: self.layout.name(component),
            registered,
            running: running || self.program_runs(component)?,
        })
    }

    /// What the app's own files say of `component`, asking nobody: registered while its definition
    /// is in place, running while its program holds its lock. For the report of a command that
    /// worked, when the service manager does not say.
    pub fn seen(&self, component: Component) -> Status {
        let lock = soyeht_platform::fs::singleton_held(&self.layout.data, component.lock());
        let running = lock.unwrap_or_else(|error| {
            soyeht_platform::log::failure("service.lock_unreadable", &error);
            false
        });
        Status {
            component,
            name: self.layout.name(component),
            registered: self.file(component).is_file(),
            running,
        }
    }

    /// Makes the data and log folders owner-only and the log files present, so the system's
    /// manager (which will not make a folder) has somewhere to append to.
    fn prepare_folders(&self, components: impl Iterator<Item = Component>) -> Result<()> {
        ensure_private_dir(&self.layout.data)?;
        ensure_private_dir(&soyeht_platform::process::detached::logs_directory(
            &self.layout.data,
        ))?;
        for component in components {
            let log = self.layout.log(component);
            OpenOptions::new()
                .create(true)
                .append(true)
                .owner_only()
                .open_no_follow(&log)?;
            set_private_file(&log)?;
        }
        Ok(())
    }
}

/// The components in the order they start, once each.
fn ordered(components: &[Component]) -> Vec<Component> {
    Component::START_ORDER
        .into_iter()
        .filter(|component| components.contains(component))
        .collect()
}

/// The bytes of a definition file: a Task Scheduler file is UTF-16, the others are text.
fn file_bytes(system: System, text: &str) -> Vec<u8> {
    match system {
        System::Windows => encode_task_file(text),
        System::Macos | System::Linux => text.as_bytes().to_vec(),
    }
}

/// Replaces the file at `path`, making its folder when missing; a link at `path` is replaced,
/// not written through. A regular file that already holds exactly `bytes` is left alone, so a
/// repair that changes nothing leaves no new modification time and no new background item for
/// the system to announce.
pub(crate) fn write_definition(path: &Path, bytes: &[u8]) -> Result<()> {
    let regular = fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file());
    if regular && fs::read(path).is_ok_and(|found| found == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic(path, bytes, WriteMode::OwnerOnly)?;
    Ok(())
}

/// Writes `bytes` to `path` and runs `register`. If `register` fails, restores the previous
/// regular file's bytes (or removes `path` when none existed) and returns `register`'s error.
pub(crate) fn with_definition(
    path: &Path,
    bytes: &[u8],
    register: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let previous = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Some(fs::read(path)?),
        Ok(_) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    write_definition(path, bytes)?;
    let result = register();
    if result.is_err() {
        // ignored: rolling back the definition after registration failed; the registration error
        // is what is reported.
        let _ = match previous {
            Some(old) => write_definition(path, &old),
            None => remove_definition(path),
        };
    }
    result
}

/// Removes a file the seam wrote; one that is already gone is what was wanted.
pub(crate) fn remove_definition(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        // A missing file is the state the caller asked for.
        _ => Ok(()),
    }
}

/// `path` as the text a command line takes.
pub(crate) fn path_text(path: &Path) -> Result<&str> {
    path.to_str().ok_or(Error::Unrepresentable("path"))
}

#[cfg(test)]
mod current_tests;
#[cfg(test)]
mod program_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod uninstall_tests;
#[cfg(test)]
mod unreachable_tests;
