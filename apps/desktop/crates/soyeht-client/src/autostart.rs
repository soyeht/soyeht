//! Starting the engine when the window finds none (ADR 0102).
//!
//! A first run on Windows or Linux has no service that keeps the engine up, so the window starts
//! the engine and the process supervisor it needs from the folder of its own executable, where a
//! release ships them side by side, and then connects. They are detached (they outlive the
//! window), use the same data directory the window resolved, and are started once: a lock in
//! that directory serialises two windows, and the endpoint is checked again under it.
//!
//! When the profile's services are registered to start at login (contract 13, section 3), the
//! window asks the service manager to start them (`soyeht service start`) before it starts a
//! program of its own, and starts none when that request is accepted: an engine of its own beside
//! a registered service would make the service fail on the engine's lock and restart every second
//! (ADR 0114). It starts its own programs only when no service is registered or the service
//! manager refused the request.
//!
//! The window leaves an engine alone when `SOYEHT_ENGINE_SOCKET` names one, and starts nothing
//! after an uninstall (ADR 0131). The decisions are here, behind [`Host`], so they are tested
//! without starting a process.

use crate::{
    diagnostics::Failure,
    login_start::{self, Registration},
    profile::{SOCKET_ENV, data_directory_of_profile, socket_override},
};
use soyeht_platform::{
    fs, log,
    process::detached::{Service, create_logs_directory, spawn_service},
};
use soyeht_protocol::{
    client_policy::SERVICE_COMMAND_MS,
    data_directory::{DATA_IS_NEWER, RESTART_SUPERVISOR_FLAG},
    profile::{ENGINE_LOG, PTYD_LOG, PTYD_SOCKET},
};
use std::{
    any::Any,
    env::consts::EXE_SUFFIX,
    ffi::{OsStr, OsString},
    fmt, io,
    path::{Path, PathBuf},
    time::Duration,
};

const ENGINE_PROGRAM: &str = "soyeht-engine";
const SUPERVISOR_PROGRAM: &str = "soyeht-ptyd";
/// Serialises the programs that start an engine. It lives in the data directory, next to the
/// engine's own `engine.lock`, and the bridge of the `ssh` route takes the same one.
const LOCK_NAME: &str = soyeht_protocol::data_directory::START_LOCK;
/// How often a start looks at whether the engine answers, and how many looks it takes before it
/// gives up: 30 seconds, which a release engine on a busy host does not use.
const POLL_MS: u64 = 100;
const POLL: Duration = Duration::from_millis(POLL_MS);
const POLLS: u32 = 300;
/// The longest a window that lost the race for the lock keeps looking, as a cap: it takes the
/// lock itself as soon as the winner lets it go, so it waits this long only for a winner that
/// holds it for as long as it can. That is `service status` and a refused `service start`, each
/// within `serviceCommandMs`, then the two waits of `start_programs` (the supervisor, then the
/// engine); a start that succeeds takes less (a status, a start, one wait).
const FOLLOWER_POLLS: u32 = 2 * POLLS + (2 * SERVICE_COMMAND_MS / POLL_MS) as u32;

/// Whether this window starts an engine when it finds none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Autostart {
    Off,
    On(Plan),
}

/// Where the engine's data lives and where its programs are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub(crate) directory: PathBuf,
    /// The folder of this executable, when the system says where it is.
    pub(crate) programs: Option<PathBuf>,
}

impl Autostart {
    /// The decision for this process: off when the environment points at an engine, else on with
    /// the profile's data directory and the folder of this executable.
    pub fn resolve() -> Self {
        Self::from_parts(
            std::env::var_os(SOCKET_ENV),
            data_directory_of_profile(),
            std::env::current_exe(),
        )
    }

    fn from_parts(
        socket_override_value: Option<OsString>,
        directory: crate::Result<PathBuf>,
        executable: io::Result<PathBuf>,
    ) -> Self {
        if socket_override(socket_override_value).is_some() {
            return Self::Off;
        }
        let Ok(directory) = directory else {
            return Self::Off;
        };
        // A system that cannot say where this program is has no folder to look in; the start
        // then names the missing program.
        let programs = match executable {
            Ok(path) => path.parent().map(Path::to_owned),
            Err(error) => {
                log::failure("desktop.executable_path_unknown", &error);
                None
            }
        };
        Self::in_directory(directory, programs)
    }

    /// A start with the data in `directory` and the programs in `programs`, when known.
    #[doc(hidden)]
    pub fn in_directory(directory: PathBuf, programs: Option<PathBuf>) -> Self {
        Self::On(Plan {
            directory,
            programs,
        })
    }
}

/// Why an engine could not be started. [`kind`](Self::kind) is what the log keeps; the message
/// is for the person and names no path.
#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    MissingProgram(&'static str),
    Directory(io::ErrorKind),
    Lock(io::ErrorKind),
    Spawn(&'static str, io::ErrorKind),
    Exited(&'static str),
    TimedOut,
    Stopped,
    /// An uninstall ended the programs while this window was open, so it does not start them
    /// again.
    Uninstalled,
    /// Only some of the profile's services are registered: the window starts none of its own
    /// programs beside them, and says how to repair the registration.
    PartialService,
    /// The data directory belongs to a newer version of Soyeht than the engine that was started.
    DataIsNewer,
}

impl StartError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MissingProgram(_) => "missing_program",
            Self::Directory(_) => "directory",
            Self::Lock(_) => "lock",
            Self::Spawn(..) => "spawn",
            Self::Exited(_) => "exited",
            Self::TimedOut => "timed_out",
            Self::Stopped => "stopped",
            Self::Uninstalled => "uninstalled",
            Self::PartialService => "partial_service",
            Self::DataIsNewer => "data_is_newer",
        }
    }
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingProgram(name) => write!(
                formatter,
                "The engine could not be started: {name} is not in the folder of this program."
            ),
            Self::Exited(name) => write!(
                formatter,
                "The engine could not be started: {name} stopped right after it started."
            ),
            Self::Spawn(name, _) => write!(
                formatter,
                "The engine could not be started: the system would not run {name}."
            ),
            Self::TimedOut => {
                formatter.write_str("The engine did not answer in time. Try opening Soyeht again.")
            }
            Self::Directory(_) | Self::Lock(_) => formatter
                .write_str("The engine could not be started: its data folder cannot be used."),
            Self::Stopped => formatter.write_str("The engine start was cancelled."),
            Self::Uninstalled => formatter.write_str(
                "Soyeht was uninstalled, so this window does not start the engine again. \
                 Close it and open Soyeht to start afresh.",
            ),
            Self::PartialService => formatter.write_str(
                "Soyeht's start at login is only partly set up, so this window does not start \
                 the engine beside it. Open Preferences, Setup, and turn on Start Soyeht at \
                 login to repair it.",
            ),
            Self::DataIsNewer => formatter.write_str(
                "This Soyeht is older than the data on this computer. Install the latest version \
                 to open it. Your data was not changed.",
            ),
        }
    }
}

impl std::error::Error for StartError {}

impl log::Failure for StartError {
    fn failure_kind(&self) -> String {
        match self {
            Self::Directory(kind) | Self::Lock(kind) | Self::Spawn(_, kind) => {
                format!("{}.{kind:?}", self.kind())
            }
            _ => self.kind().to_owned(),
        }
    }
}

/// What a start touches outside this module, so the decisions can be tested.
pub(crate) trait Host {
    fn engine_reachable(&self) -> bool;
    /// Whether an uninstall ended the programs while this window was open.
    fn uninstalled(&self) -> bool;
    fn supervisor_reachable(&self) -> bool;
    /// How much of the login start the profile's services have. A window that cannot tell (no
    /// `soyeht` program beside it) says none.
    fn service_registration(&self) -> Registration;
    /// Asks the service manager to start what is registered. False when it did not accept the
    /// request.
    fn start_service(&self) -> bool;
    /// Rewrites and starts stale registered services for this copy's programs. False on failure.
    fn repair_service(&self) -> bool;
    fn program_exists(&self, path: &Path) -> bool;
    /// Takes the lock that serialises starts: `None` when another start holds it. The lock
    /// ends when the returned value is dropped.
    fn lock(&self) -> io::Result<Option<Box<dyn Any>>>;
    /// Makes the folder the programs' logs go to.
    fn prepare_logs(&self) -> io::Result<()>;
    /// Starts `program`. `restart_supervisor` is the supervisor's program, which the engine is
    /// told to start again when it loses the supervisor (the window is not there to do it).
    fn start(
        &self,
        program: &Path,
        log_name: &str,
        restart_supervisor: Option<&Path>,
    ) -> io::Result<Box<dyn Started>>;
    /// Waits one poll. False when the application has stopped and the start should end.
    fn pause(&self) -> bool;
    /// Removes a stale `data-is-newer` note before this start asks the service or spawns an engine.
    fn clear_newer_data_note(&self);
    /// Whether the engine wrote a `data-is-newer` note in the data directory.
    fn data_is_newer(&self) -> bool;
}

pub(crate) trait Started {
    fn exited(&mut self) -> bool;
}

/// Makes sure an engine answers: returns at once when one does, waits for a start that another
/// window is making, and otherwise asks a registered service to start or, when there is none (or
/// it refused), starts the supervisor (when it is not running) and the engine itself and waits
/// until the engine answers. It starts nothing when an uninstall ended the programs while the
/// window was open: the person asked for them to go.
pub(crate) fn ensure(plan: &Plan, host: &impl Host) -> Result<(), StartError> {
    if host.engine_reachable() {
        return Ok(());
    }
    if host.uninstalled() {
        return Err(StartError::Uninstalled);
    }
    // One window decides at a time (ADR 0102), and only the one that holds the lock asks the
    // service manager, which can take a while to answer. A window that does not get it looks again
    // at every poll: the winner ends by bringing the engine up, or by letting go of the lock when
    // its start failed, and then this window decides for itself (and says at once what stopped
    // the winner, if the same thing stops it).
    let mut looks = 0;
    let _lock = loop {
        match host
            .lock()
            .map_err(|error| StartError::Lock(error.kind()))?
        {
            Some(lock) => break lock,
            None if host.engine_reachable() => return Ok(()),
            None if host.uninstalled() => return Err(StartError::Uninstalled),
            None if looks >= FOLLOWER_POLLS => return Err(StartError::TimedOut),
            None if !host.pause() => return Err(StartError::Stopped),
            None => looks += 1,
        }
    };
    // The engine may have come up, or an uninstall may have run, while waiting for the lock.
    if host.engine_reachable() {
        return Ok(());
    }
    if host.uninstalled() {
        return Err(StartError::Uninstalled);
    }
    // Drop any note left by an earlier start so only a note from this start ends the wait.
    host.clear_newer_data_note();
    // The service started, so the engine is its to bring up; a start that failed leaves the
    // window to start its own. A service starts the programs from the folder it was registered
    // with, so the folder of this window needs to hold them only for a start of its own. With
    // only part of the services registered the window starts nothing: its own programs would
    // run beside a unit that starts at the next login and fails on their lock.
    match host.service_registration() {
        Registration::Stale if host.repair_service() => return wait_for_engine(host),
        Registration::Full if host.start_service() => return wait_for_engine(host),
        Registration::Partial => return Err(StartError::PartialService),
        Registration::Full | Registration::Stale | Registration::None => {}
    }
    let (programs, engine) = programs_of(plan, host)?;
    start_programs(host, &programs, &engine)
}

/// Waits until the engine answers, for one the service manager is starting.
fn wait_for_engine(host: &impl Host) -> Result<(), StartError> {
    wait_until(
        host,
        ENGINE_PROGRAM,
        POLLS,
        || host.engine_reachable(),
        &mut || false,
    )
}

/// The folder of this window's programs and the engine in it.
fn programs_of(plan: &Plan, host: &impl Host) -> Result<(PathBuf, PathBuf), StartError> {
    let programs = plan
        .programs
        .clone()
        .ok_or(StartError::MissingProgram(ENGINE_PROGRAM))?;
    let engine = program_path(host, &programs, ENGINE_PROGRAM)?;
    Ok((programs, engine))
}

/// Starts the supervisor, when it does not answer, and the engine, from `programs`, and waits
/// until the engine answers.
fn start_programs(host: &impl Host, programs: &Path, engine: &Path) -> Result<(), StartError> {
    // A supervisor that answers needs no program next to the window.
    let supervisor = if host.supervisor_reachable() {
        None
    } else {
        Some(program_path(host, programs, SUPERVISOR_PROGRAM)?)
    };
    host.prepare_logs()
        .map_err(|error| StartError::Directory(error.kind()))?;
    if let Some(supervisor) = supervisor {
        let mut started = launch(host, &supervisor, SUPERVISOR_PROGRAM, PTYD_LOG, None)?;
        wait_until(
            host,
            SUPERVISOR_PROGRAM,
            POLLS,
            || host.supervisor_reachable(),
            &mut || started.exited(),
        )?;
    }
    // The engine keeps the supervisor it was given up, when the supervisor can be found.
    let restart = program_file(programs, SUPERVISOR_PROGRAM);
    let restart = host.program_exists(&restart).then_some(restart);
    let mut started = launch(host, engine, ENGINE_PROGRAM, ENGINE_LOG, restart.as_deref())?;
    wait_until(
        host,
        ENGINE_PROGRAM,
        POLLS,
        || host.engine_reachable(),
        &mut || started.exited(),
    )
}

pub(crate) fn program_file(programs: &Path, name: &str) -> PathBuf {
    programs.join(format!("{name}{EXE_SUFFIX}"))
}

fn program_path(
    host: &impl Host,
    programs: &Path,
    name: &'static str,
) -> Result<PathBuf, StartError> {
    let path = program_file(programs, name);
    if host.program_exists(&path) {
        Ok(path)
    } else {
        Err(StartError::MissingProgram(name))
    }
}

fn launch(
    host: &impl Host,
    path: &Path,
    name: &'static str,
    log_name: &str,
    restart_supervisor: Option<&Path>,
) -> Result<Box<dyn Started>, StartError> {
    host.start(path, log_name, restart_supervisor)
        .map_err(|error| StartError::Spawn(name, error.kind()))
}

/// Polls `ready` until it holds. `exited` says that `name`, the program being waited for, has
/// ended.
fn wait_until(
    host: &impl Host,
    name: &'static str,
    polls: u32,
    ready: impl Fn() -> bool,
    exited: &mut dyn FnMut() -> bool,
) -> Result<(), StartError> {
    for _ in 0..polls {
        if ready() {
            return Ok(());
        }
        if name == ENGINE_PROGRAM && host.data_is_newer() {
            return Err(StartError::DataIsNewer);
        }
        if exited() {
            return Err(StartError::Exited(name));
        }
        if !host.pause() {
            return Err(StartError::Stopped);
        }
    }
    Err(StartError::TimedOut)
}

/// The real host: the endpoints and files of one data directory.
pub(crate) struct Local<'a> {
    pub plan: &'a Plan,
    pub socket: &'a Path,
    pub stopped: &'a dyn Fn() -> bool,
    pub watch: &'a Watch,
}

/// What a window knows of the data it works in, to tell an uninstall that happened while it was
/// open from a state that was there before it.
pub(crate) struct Watch {
    directory: Option<PathBuf>,
    /// What an uninstall had left in the data directory when the window began, if anything.
    baseline: Option<String>,
    /// An engine answered this window at some point.
    had_engine: bool,
}

impl Watch {
    /// The window begins: the record an earlier uninstall left is what an uninstall now is
    /// told from. Nothing is compared with a clock.
    pub(crate) fn begin(autostart: &Autostart) -> Self {
        let directory = match autostart {
            Autostart::On(plan) => Some(plan.directory.clone()),
            Autostart::Off => None,
        };
        let baseline = directory.as_deref().and_then(record);
        Self {
            directory,
            baseline,
            had_engine: false,
        }
    }

    /// The record in the data directory is the person's own doing (they turned the login start
    /// off in this window, which ends the services with an uninstall): the window takes it as
    /// its baseline and starts afresh.
    pub(crate) fn accept_current(&mut self) {
        self.baseline = self.directory.as_deref().and_then(record);
    }

    /// A connection was made: an engine answers this window.
    pub(crate) fn engine_answered(&mut self) {
        self.had_engine = true;
    }

    /// Whether an uninstall ended the programs while the window was open: it left a record
    /// that is new or changed since the window began, or it deleted the data
    /// (`--delete-data`), which takes the engine's lock file with it, after the window had an
    /// engine there. The folder itself can stay, with another profile's folder inside it. A
    /// first run has no lock file yet, and a window that begins after an uninstall takes the
    /// record it finds as its baseline: it starts afresh.
    pub(crate) fn uninstalled(&self) -> bool {
        let Some(directory) = self.directory.as_deref() else {
            return false;
        };
        let current = record(directory);
        let left = current.is_some() && current != self.baseline;
        // Only a lock file known to be gone counts: an error (no access, a failing disk) says
        // nothing about the data.
        let deleted =
            self.had_engine && matches!(directory.join(fs::ENGINE_LOCK).try_exists(), Ok(false));
        left || deleted
    }
}

/// What an uninstall left in `directory`. A record that cannot be read is logged and counts as
/// none.
fn record(directory: &Path) -> Option<String> {
    match fs::uninstall_record(directory) {
        Ok(record) => record,
        Err(error) => {
            log::failure("desktop.uninstall_record_unreadable", &error);
            None
        }
    }
}

impl Host for Local<'_> {
    fn engine_reachable(&self) -> bool {
        crate::transport::connect(self.socket).is_ok()
    }

    fn uninstalled(&self) -> bool {
        self.watch.uninstalled()
    }

    fn supervisor_reachable(&self) -> bool {
        soyeht_platform::local::connect(&self.plan.directory.join(PTYD_SOCKET)).is_ok()
    }

    fn service_registration(&self) -> Registration {
        match login_start::status() {
            Ok(registration) => registration,
            // No `soyeht` program beside the window: a copy with no service to ask.
            Err(Failure::Unavailable) => Registration::None,
            Err(failure) => {
                // None is the safe answer: the window starts its own programs, as it did before
                // a service could be registered.
                log::failure("desktop.service_status_failed", &failure);
                Registration::None
            }
        }
    }

    fn start_service(&self) -> bool {
        match login_start::start(&login_start::real) {
            Ok(()) => true,
            Err(failure) => {
                log::failure("desktop.service_start_failed", &failure);
                false
            }
        }
    }

    fn repair_service(&self) -> bool {
        match login_start::register() {
            Ok(()) => true,
            Err(failure) => {
                log::failure("desktop.service_repair_failed", &failure);
                false
            }
        }
    }

    fn program_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn lock(&self) -> io::Result<Option<Box<dyn Any>>> {
        match fs::lock_singleton(&self.plan.directory, LOCK_NAME) {
            Ok(lock) => Ok(Some(Box::new(lock))),
            Err(fs::LockError::Held) => Ok(None),
            Err(fs::LockError::Io(error)) => Err(error),
        }
    }

    fn prepare_logs(&self) -> io::Result<()> {
        create_logs_directory(&self.plan.directory).map(drop)
    }

    fn start(
        &self,
        program: &Path,
        log_name: &str,
        restart_supervisor: Option<&Path>,
    ) -> io::Result<Box<dyn Started>> {
        let mut extra = Vec::new();
        if let Some(supervisor) = restart_supervisor {
            extra.extend([OsStr::new(RESTART_SUPERVISOR_FLAG), supervisor.as_os_str()]);
        }
        let service = spawn_service(program, &self.plan.directory, log_name, &extra)?;
        Ok(Box::new(service))
    }

    fn pause(&self) -> bool {
        std::thread::sleep(POLL);
        !(self.stopped)()
    }

    fn clear_newer_data_note(&self) {
        match std::fs::remove_file(self.plan.directory.join(DATA_IS_NEWER)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                log::failure("desktop.data_is_newer_note_clear_failed", &error);
            }
            _ => {}
        }
    }

    fn data_is_newer(&self) -> bool {
        match self.plan.directory.join(DATA_IS_NEWER).try_exists() {
            Ok(exists) => exists,
            Err(error) => {
                log::failure("desktop.data_is_newer_note_unreadable", &error);
                false
            }
        }
    }
}

impl Started for Service {
    fn exited(&mut self) -> bool {
        self.has_ended()
    }
}

#[cfg(test)]
mod stale_tests;
#[cfg(test)]
mod tests;
