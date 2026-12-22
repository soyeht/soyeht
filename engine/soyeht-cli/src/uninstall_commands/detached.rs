//! The uninstall a window asks for before it quits (ADR 0118): `--detach` starts this command
//! again as a program of its own, which `--after PID` makes wait for the window to end, so that
//! nothing writes the data back while it is deleted. Nobody reads that program's output, so a
//! failure is shown in a message of the system.

use super::{Failure, LEFT_BEHIND, Options, SKIPPED, app, complete, notice, plan};
use crate::args::invalid;
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::client_policy::{
    UNINSTALL_APP_LEFT, UNINSTALL_FAILED, UNINSTALL_LEFT_BEHIND, UNINSTALL_LOG,
    UNINSTALL_OTHER_WINDOW, UNINSTALL_PARTLY, UNINSTALL_PARTLY_DATA, UNINSTALL_SKIPPED,
    UNINSTALL_STILL_OPEN,
};
use soyeht_service::{Commands, Layout};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// How long the window is given to end after it asked to be uninstalled.
const APP_WAIT: Duration = Duration::from_secs(60);

/// The folder, in the person's own log folder, of the logs of the programs that uninstall for a
/// window: outside the data they delete, and nobody else's.
const LOG_FOLDER: &str = "soyeht-next-uninstall";

/// The log of the program that waits for the window `after`, under the log folder `base`.
pub(super) fn log_file(base: &Path, profile: &str, after: u32) -> PathBuf {
    base.join(LOG_FOLDER).join(format!("{profile}-{after}.log"))
}

/// How the program a window started says what did not work.
pub(super) struct Telling<'a> {
    /// Its log, which every message names and which stays whenever there is a message.
    pub(super) log: &'a Path,
    /// False for a run at a terminal, which prints what it has to say.
    pub(super) alert: bool,
}

/// Checks what a detached run would refuse, while the window can still say so, then starts it.
/// `spawn` starts a program with its arguments and log.
pub(super) fn start(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    base: &Path,
    executable: &Path,
    log: &Path,
    spawn: impl FnOnce(&Path, &[&OsStr], &Path) -> io::Result<()>,
) -> Result<Value> {
    let Some(after) = options.after else {
        return Err(invalid("--detach needs --after PID"));
    };
    plan(layout, options, base)?;
    if options.remove_app {
        app::plan(layout, commands, base, executable)?;
    }
    let mut arguments: Vec<OsString> = vec![
        "--profile".into(),
        layout.profile.name.into(),
        "--data-dir".into(),
        layout.data.clone().into_os_string(),
        "uninstall".into(),
        "--after".into(),
        after.to_string().into(),
    ];
    for (given, flag) in [
        (options.delete_data, "--delete-data"),
        (options.delete_projects, "--delete-projects"),
        (options.yes, "--yes"),
        (options.remove_app, "--remove-app"),
    ] {
        if given {
            arguments.push(flag.into());
        }
    }
    let arguments: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
    if let Some(folder) = log.parent() {
        soyeht_platform::fs::ensure_private_dir(folder).map_err(io::Error::from)?;
    }
    spawn(executable, &arguments, log)?;
    Ok(json!({ "detached": true }))
}

/// Waits for the window, uninstalls, and says what did not work. `ended` waits for the window's
/// process.
pub(super) fn run(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    place: (&Path, Duration),
    executable: &Path,
    ended: impl FnOnce(u32, Duration) -> io::Result<bool>,
    telling: &Telling,
) -> Result<Value> {
    let Some(after) = options.after else {
        return Err(invalid("--after needs a process id"));
    };
    let tell = |text: &str| {
        if telling.alert {
            let text = format!("{text}\n\n{UNINSTALL_LOG} {}", telling.log.display());
            notice::tell(commands, layout.system, &text);
        }
    };
    match ended(after, APP_WAIT) {
        Ok(true) => {}
        Ok(false) => {
            tell(UNINSTALL_STILL_OPEN);
            return Err(invalid("The window is still open; nothing was changed"));
        }
        Err(error) => {
            tell(UNINSTALL_FAILED);
            return Err(error.into());
        }
    }
    let no_question = |_: &Layout| Err(invalid("A detached uninstall asks nothing"));
    match complete(layout, commands, options, place, executable, no_question) {
        Ok(value) => {
            // The data is gone, and these name what stayed of it.
            let mut stayed = Vec::new();
            if let Some(left) = value[LEFT_BEHIND].as_array() {
                let left: Vec<&str> = left.iter().filter_map(Value::as_str).collect();
                stayed.push(format!("{UNINSTALL_LEFT_BEHIND} {}", left.join("; ")));
            }
            if let Some(skipped) = value[SKIPPED].as_str() {
                stayed.push(format!("{UNINSTALL_SKIPPED} {skipped}"));
            }
            if stayed.is_empty() {
                // The log of a run that removed everything says nothing anyone needs.
                discard(telling.log);
            } else {
                tell(&stayed.join("\n\n"));
            }
            Ok(value)
        }
        Err(Failure::Unchanged(error)) => {
            tell(UNINSTALL_FAILED);
            Err(error)
        }
        Err(failure @ Failure::OtherWindow(process)) => {
            tell(&format!("{UNINSTALL_OTHER_WINDOW} {process}"));
            Err(failure.into_error())
        }
        Err(Failure::Partly(error)) => {
            if options.delete_data {
                tell(&format!("{UNINSTALL_PARTLY} {UNINSTALL_PARTLY_DATA}"));
            } else {
                tell(UNINSTALL_PARTLY);
            }
            Err(error)
        }
        Err(Failure::App(error)) => {
            tell(UNINSTALL_APP_LEFT);
            Err(error)
        }
    }
}

/// Removes the log and then its folder, when nothing else is in it.
fn discard(log: &Path) {
    match fs::remove_file(log) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return soyeht_platform::log::failure("uninstall.log_not_removed", &error),
    }
    let Some(folder) = log.parent() else { return };
    match fs::remove_dir(folder) {
        Ok(()) => {}
        // Another run's log is still there.
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
        Err(error) => soyeht_platform::log::failure("uninstall.log_not_removed", &error),
    }
}

#[cfg(test)]
mod tests;
