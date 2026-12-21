//! The uninstall a window asks for before it quits (ADR 0118): `--detach` starts this command
//! again as a program of its own, which `--after PID` makes wait for the window to end, so that
//! nothing writes the data back while it is deleted. Nobody reads that program's output, so a
//! failure is shown in a message of the system.

use super::{Failure, LEFT_BEHIND, Options, app, complete, notice};
use crate::args::invalid;
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::client_policy::{
    UNINSTALL_APP_LEFT, UNINSTALL_FAILED, UNINSTALL_LEFT_BEHIND, UNINSTALL_STILL_OPEN,
};
use soyeht_service::{Commands, Layout, plan_removal};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// How long the window is given to end after it asked to be uninstalled.
const APP_WAIT: Duration = Duration::from_secs(60);

/// The log of the program that waits for the window `after`: outside the data, which it deletes.
fn log_file(after: u32) -> PathBuf {
    std::env::temp_dir().join(format!("soyeht-next-uninstall-{after}.log"))
}

/// Checks what a detached run would refuse, while the window can still say so, then starts it.
/// `spawn` starts a program with its arguments and log.
pub(super) fn start(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    base: &Path,
    executable: &Path,
    spawn: impl FnOnce(&Path, &[&OsStr], &Path) -> io::Result<()>,
) -> Result<Value> {
    let Some(after) = options.after else {
        return Err(invalid("--detach needs --after PID"));
    };
    if options.delete_data {
        plan_removal(layout, base)?;
    }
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
        (options.yes, "--yes"),
        (options.remove_app, "--remove-app"),
    ] {
        if given {
            arguments.push(flag.into());
        }
    }
    let arguments: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
    spawn(executable, &arguments, &log_file(after))?;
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
) -> Result<Value> {
    let Some(after) = options.after else {
        return Err(invalid("--after needs a process id"));
    };
    let tell = |text: &str| notice::tell(commands, layout.system, text);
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
            // The data is gone, and this names what stayed of it.
            if let Some(left) = value[LEFT_BEHIND].as_array() {
                let left: Vec<&str> = left.iter().filter_map(Value::as_str).collect();
                tell(&format!("{UNINSTALL_LEFT_BEHIND} {}", left.join("; ")));
            }
            // The log of a run that worked says nothing anyone needs.
            match fs::remove_file(log_file(after)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => soyeht_platform::log::failure("uninstall.log_not_removed", &error),
            }
            Ok(value)
        }
        Err(Failure::Uninstall(error)) => {
            tell(UNINSTALL_FAILED);
            Err(error)
        }
        Err(Failure::App(error)) => {
            tell(UNINSTALL_APP_LEFT);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests;
