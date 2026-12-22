//! `soyeht uninstall`: stops and unregisters the engine and the supervisor of the profile, and
//! keeps the person's data unless `--delete-data` asks for it (ADR 0118). Like the service
//! commands it never connects to the engine.
//!
//! A window that uninstalls itself adds `--detach --after PID` and, with `--remove-app`, has the
//! app's own files removed too (`detached`, `app`). Typed in a Soyeht terminal, which the
//! uninstall closes, the command hands the work to such a run itself (`handover`).

mod app;
mod detached;
mod handover;
mod notice;

use crate::{args::invalid, service_commands::report};
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::profile::Profile;
use soyeht_service::{
    Commands, Component, Layout, MacAppData, Manager, Real, System, plan_removal,
    remove_mac_app_data,
};
use std::{
    ffi::OsStr,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long the programs are given to end, after their services are unregistered, before the
/// data they hold open is deleted.
const STOP_WAIT: Duration = Duration::from_secs(15);

/// The field of the report that names what could not be removed. A report that has it ends the
/// command with a failure.
pub const LEFT_BEHIND: &str = "leftBehind";

/// The field that says why what a Mac keeps outside the data folder was left alone.
const SKIPPED: &str = "skipped";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Options {
    delete_data: bool,
    yes: bool,
    /// Remove the app's own files after the uninstall.
    remove_app: bool,
    /// Start the uninstall as a program of its own and return.
    detach: bool,
    /// The window to wait for before anything changes.
    after: Option<u32>,
    /// The log of a run handed over from a terminal, which stays for the person to read.
    log: Option<PathBuf>,
}

fn parse(args: &[&str]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--delete-data" => options.delete_data = true,
            "--yes" => options.yes = true,
            "--remove-app" => options.remove_app = true,
            "--detach" => options.detach = true,
            "--after" => {
                let pid = args.next().and_then(|pid| pid.parse().ok());
                options.after = Some(pid.ok_or_else(|| invalid("--after needs a process id"))?);
            }
            "--log" => {
                let log = args.next().ok_or_else(|| invalid("--log needs a file"))?;
                options.log = Some(PathBuf::from(log));
            }
            other => return Err(invalid(format!("Unknown option: {other}"))),
        }
    }
    if options.yes && !options.delete_data {
        return Err(invalid("--yes confirms --delete-data; pass both"));
    }
    if options.log.is_some() && options.after.is_none() {
        return Err(invalid("--log goes with --after PID"));
    }
    if options.detach && options.after.is_none() {
        return Err(invalid("--detach needs --after PID"));
    }
    if options.after.is_some() && options.delete_data && !options.yes {
        return Err(invalid(
            "--after cannot ask on a terminal; pass --yes to confirm --delete-data",
        ));
    }
    Ok(options)
}

pub fn execute(profile: &'static Profile, directory: PathBuf, args: &[String]) -> Result<Value> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let options = parse(&args)?;
    let layout = Layout::current(profile, directory)?;
    let base = soyeht_platform::dirs::data_base()
        .ok_or(soyeht_service::Error::Environment("the data folder"))?;
    let place = (base.as_path(), STOP_WAIT);
    let executable = std::env::current_exe()?;
    let logs = || {
        soyeht_platform::dirs::log_base()
            .ok_or(soyeht_service::Error::Environment("the log folder"))
    };
    let Some(after) = options.after else {
        return match handover::current(&layout) {
            handover::Way::Stays => complete(
                &layout,
                &Real,
                &options,
                place,
                &executable,
                ask_on_terminal,
            )
            .map_err(Failure::into_error),
            from => handover::hand_over(
                from,
                &layout,
                &Real,
                &options,
                (&base, &executable, &logs()?),
                ask_on_terminal,
                handover::in_a_session,
            ),
        };
    };
    let log = match &options.log {
        Some(log) => log.clone(),
        None => detached::log_file(&logs()?, profile.name, after),
    };
    if options.detach {
        // A window that was itself started from a terminal is in the supervisor's unit.
        let from = handover::current(&layout);
        let spawn = |program: &Path, arguments: &[&OsStr], log: &Path| match from {
            handover::Way::Unit => {
                handover::in_a_unit(&Real, after, program, arguments, log).map_err(io::Error::other)
            }
            _ => handover::in_a_session(program, arguments, log),
        };
        return detached::start(&layout, &Real, &options, &base, &executable, &log, spawn);
    }
    let telling = detached::Telling {
        log: &log,
        // Someone who typed the command reads it where they typed it.
        alert: !io::stderr().is_terminal(),
        keep: options.log.is_some(),
    };
    detached::run(
        &layout,
        &Real,
        &options,
        place,
        &executable,
        soyeht_platform::process::wait_for_exit,
        &telling,
    )
}

/// Which part of [`complete`] did not work, which a window's uninstall tells the person.
#[derive(Debug)]
enum Failure {
    /// Nothing was changed.
    Unchanged(soyeht_cli::Error),
    /// The uninstall had begun: a service may be unregistered and some of the data gone.
    Partly(soyeht_cli::Error),
    /// The services and the data are as asked, and the app's own files are still there.
    App(soyeht_cli::Error),
}

impl Failure {
    fn into_error(self) -> soyeht_cli::Error {
        match self {
            Self::Unchanged(error) | Self::Partly(error) | Self::App(error) => error,
        }
    }

    /// For an error met before anything changed.
    fn unchanged(error: impl Into<soyeht_cli::Error>) -> Self {
        Self::Unchanged(error.into())
    }

    /// For an error met once the uninstall had begun.
    fn partly(error: impl Into<soyeht_cli::Error>) -> Self {
        Self::Partly(error.into())
    }
}

/// [`uninstall`] and then, with `--remove-app`, the app's own files, which are decided first so
/// that a refusal changes nothing.
fn complete(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    place: (&Path, Duration),
    executable: &Path,
    ask: impl FnOnce(&Layout) -> Result<String>,
) -> std::result::Result<Value, Failure> {
    let app = if options.remove_app {
        app::plan(layout, commands, place.0, executable).map_err(Failure::Unchanged)?
    } else {
        None
    };
    let mut result = uninstall(layout, commands, options, place, ask)?;
    let removed = match &app {
        Some(app) => app.remove(commands).map_err(Failure::App)?,
        None => false,
    };
    result["appRemoved"] = json!(removed);
    Ok(result)
}

/// The steps: check the deletion, which changes nothing; confirm, so a "no" changes nothing
/// either; then unregister, engine first; then delete. A deletion that would be refused is
/// refused before any service is touched. `place` is the system's folder for application data
/// and how long the programs get to stop.
fn uninstall(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    place: (&Path, Duration),
    ask: impl FnOnce(&Layout) -> Result<String>,
) -> std::result::Result<Value, Failure> {
    let (base, wait) = place;
    let removal = if options.delete_data {
        plan_removal(layout, base).map_err(Failure::unchanged)?
    } else {
        None
    };
    let manager = Manager::new(layout, commands);
    manager
        .require_manager(&Component::START_ORDER)
        .map_err(Failure::unchanged)?;
    confirm(layout, options, ask).map_err(Failure::Unchanged)?;
    manager
        .uninstall(&Component::START_ORDER)
        .map_err(Failure::partly)?;
    let deleted = match removal {
        Some(removal) => {
            removal.execute(wait).map_err(Failure::partly)?;
            true
        }
        None => false,
    };
    // The Mac app keeps its settings and its web panes' storage outside the data directory. What
    // stays of it goes in the report: the data is gone by now.
    let app = if options.delete_data {
        remove_mac_app_data(layout, base, commands)
    } else {
        MacAppData::default()
    };
    let mut result = report(&manager, &Component::START_ORDER).map_err(Failure::partly)?;
    result["dataDeleted"] = json!(deleted);
    if let Some(skipped) = app.skipped {
        result[SKIPPED] = json!(skipped);
    }
    if !app.left.is_empty() {
        result[LEFT_BEHIND] = json!(app.left);
    }
    Ok(result)
}

/// Asks before the data is deleted, unless `--yes` said so already.
fn confirm(
    layout: &Layout,
    options: &Options,
    ask: impl FnOnce(&Layout) -> Result<String>,
) -> Result<()> {
    if options.delete_data && !options.yes && !confirms(&ask(layout)?, layout.profile.name) {
        return Err(invalid("Not confirmed; nothing was changed"));
    }
    Ok(())
}

/// Whether `answer` is the name of the profile whose data is about to go.
fn confirms(answer: &str, profile: &str) -> bool {
    answer.trim() == profile
}

/// The question, on standard error, and the line the person types. Without a terminal there is
/// nobody to ask, and a script says `--yes`.
fn ask_on_terminal(layout: &Layout) -> Result<String> {
    if !io::stdin().is_terminal() {
        return Err(invalid(
            "--delete-data asks for confirmation on a terminal; pass --yes to confirm without one",
        ));
    }
    let profile = layout.profile.name;
    write!(io::stderr(), "{}", warning(layout, profile))?;
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer)
}

/// What the person is about to lose, and how to say yes.
fn warning(layout: &Layout, profile: &str) -> String {
    let outside = if layout.system == System::Macos {
        " On this Mac it also deletes the app's settings, the logins of its web panes and the \
         saved voice provider keys (quit the app first)."
    } else {
        ""
    };
    format!(
        "This deletes ALL Soyeht data of the {profile} profile (workspaces, transcripts, \
         settings, logs, and the project folders Soyeht made, with the files in them) in {}.\
         {outside}\nIt cannot be undone. Type the profile name ({profile}) to confirm: ",
        layout.data.display()
    )
}

#[cfg(test)]
mod tests;
