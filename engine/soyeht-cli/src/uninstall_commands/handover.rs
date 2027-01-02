//! `soyeht uninstall` typed in a Soyeht terminal (contract 13, section 7). Ending the
//! supervisor closes the terminal and, under systemd, ends everything in its unit, so the
//! command cannot finish from there: it checks and asks what it has to, says what will happen
//! and where the result is written, and hands the work to a run of its own.

use super::{Options, confirm, detached, open_windows};
use crate::args::invalid;
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_platform::fs::{ENGINE_LOCK, OpenOptionsPrivateExt as _, PTYD_LOCK, ensure_private_dir};
use soyeht_service::{Commands, Component, Layout, Manager, System};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

/// What a terminal is told when it cannot hand the work on.
pub(super) const STUCK: &str = "This is a Soyeht terminal, and ending Soyeht would end this \
    command half way. Run `soyeht uninstall` from a terminal outside Soyeht; nothing was changed";

/// What ending the profile's programs would do to this command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// Nothing: it can do the work itself.
    Stays,
    /// The supervisor started this shell: a run in a session of its own outlives the terminal.
    Session,
    /// This process is in the systemd unit of one of the programs, which is ended with
    /// everything in it: the run is a unit of its own.
    Unit,
    /// Windows, where what a terminal starts cannot leave the job the supervisor holds it in.
    Stuck,
}

/// [`current`] from what it reads: `cgroup` is this process's `/proc/self/cgroup` (empty away
/// from Linux), `units` the names of the programs' systemd units, `holders` the processes that
/// hold the programs' locks and `ancestors` the processes above this one. A terminal is below
/// the supervisor; a command an agent runs is below the engine.
fn way(
    system: System,
    cgroup: &str,
    units: [&str; 2],
    holders: [Option<u32>; 2],
    ancestors: &[u32],
) -> Way {
    let in_a_unit = cgroup.split(['/', '\n']).any(|part| units.contains(&part));
    if system == System::Linux && in_a_unit {
        return Way::Unit;
    }
    if !holders
        .iter()
        .flatten()
        .any(|holder| ancestors.contains(holder))
    {
        Way::Stays
    } else if system == System::Windows {
        Way::Stuck
    } else {
        Way::Session
    }
}

/// The processes that run the programs of the data directory, as their locks name them.
fn holders(data: &Path) -> [Option<u32>; 2] {
    [PTYD_LOCK, ENGINE_LOCK].map(|lock| {
        soyeht_platform::fs::singleton_process(data, lock).unwrap_or_else(|error| {
            soyeht_platform::log::failure("uninstall.program_unknown", &error);
            None
        })
    })
}

/// What ending this profile's programs would do to this command.
pub(super) fn current(layout: &Layout) -> Way {
    // A system without it has no control groups to be in.
    let cgroup = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    way(
        layout.system,
        &cgroup,
        Component::START_ORDER.map(|component| layout.name(component)),
        holders(&layout.data),
        &soyeht_platform::process::ancestors(std::process::id()),
    )
}

/// Does everything that can be refused or asked while the terminal is there, then starts the
/// run that uninstalls once this command has ended. `places` are the system's data folder, this
/// program and the log folder; `terminal` reads the confirmation and writes the announcement,
/// and `session` starts a program in a session of its own.
pub(super) fn hand_over(
    from: Way,
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    places: (&Path, &Path, &Path),
    terminal: (impl FnOnce(&Layout) -> Result<String>, impl Write),
    session: impl FnOnce(&Path, &[&OsStr], &Path) -> io::Result<()>,
) -> Result<Value> {
    if from == Way::Stuck {
        return Err(invalid(STUCK));
    }
    let (base, executable, logs) = places;
    let (ask, mut out) = terminal;
    require_manager(layout, commands)?;
    detached::preflight(layout, commands, options, base, executable)?;
    confirm(layout, options, ask)?;
    let waits = !open_windows(layout, 0)?.is_empty();
    let after = std::process::id();
    let log = detached::log_file(logs, layout.profile.name, after);
    if let Some(folder) = log.parent() {
        ensure_private_dir(folder).map_err(io::Error::from)?;
    }
    // Made here so that it is the person's alone: the service manager would make it with the
    // usual permissions.
    OpenOptions::new()
        .create(true)
        .append(true)
        .owner_only()
        .open_no_follow(&log)?;
    // The person confirmed here, where they could be asked.
    let run = Options {
        yes: options.delete_data,
        ..options.clone()
    };
    let arguments = detached::arguments(layout, &run, after, Some(&log));
    let arguments: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
    let started = match from {
        Way::Unit => in_a_unit(commands, after, executable, &arguments, &log),
        _ => session(executable, &arguments, &log).map_err(Into::into),
    };
    if let Err(error) = started {
        detached::discard(&log);
        return Err(error);
    }
    // ignored: the detached uninstall is already running; a closed stderr does not undo it.
    let _ = writeln!(out, "{}", announcement(waits, &log));
    Ok(json!({ "handedOver": true, "log": log }))
}

/// What the person reads before the terminal closes. With a window open it does not close
/// shortly, and may not at all.
fn announcement(window_open: bool, log: &Path) -> String {
    let when = if window_open {
        format!(
            "Close the Soyeht window: the uninstall starts once it is closed, which closes this \
             terminal. After {} minutes it gives up, and nothing is changed.",
            detached::WINDOW_LOOKS / 60
        )
    } else {
        "The uninstall runs on its own: this terminal will close in a few seconds.".to_owned()
    };
    format!(
        "This is a Soyeht terminal, so uninstalling Soyeht closes it and ends this command with \
         it.\n{when}\nA message of the system says how it ended. Where none can be shown, or if it does \
         not finish, read {}",
        log.display()
    )
}

/// Starts `program` in a session of its own, away from the folders it deletes, writing to `log`.
/// Windows does not delete a file a program holds open, so there the program starts without one
/// and [`detached`] writes the log when there is something to keep.
pub(super) fn in_a_session(program: &Path, arguments: &[&OsStr], log: &Path) -> io::Result<()> {
    let folder = std::env::temp_dir();
    let log = (!cfg!(windows)).then_some(log);
    soyeht_platform::process::detached::spawn_detached_in(&folder, program, arguments, log)
        .map(drop)
}

/// The variables that say where the person's folders are. The run of its own gets them as this
/// command has them, empty when unset, so both find the same data, units and log.
fn folders() -> [(&'static str, OsString); 3] {
    [
        ("XDG_CONFIG_HOME", std::env::var_os("XDG_CONFIG_HOME")),
        ("XDG_DATA_HOME", std::env::var_os("XDG_DATA_HOME")),
        ("XDG_STATE_HOME", std::env::var_os("XDG_STATE_HOME")),
    ]
    .map(|(name, value)| (name, value.unwrap_or_default()))
}

/// Starts `program` as a transient unit of the person's systemd manager, outside the units it
/// is about to end, writing to `log`.
pub(super) fn in_a_unit(
    commands: &impl Commands,
    after: u32,
    program: &Path,
    arguments: &[&OsStr],
    log: &Path,
) -> Result<()> {
    let text = |value: &OsStr| {
        value
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| invalid("A path is not text"))
    };
    let log = text(log.as_os_str())?;
    let mut words = vec![
        "--user".to_owned(),
        "--collect".to_owned(),
        "--quiet".to_owned(),
        format!("--unit={}-{after}", detached::LOG_FOLDER),
        format!("--property=StandardOutput=append:{log}"),
        format!("--property=StandardError=append:{log}"),
    ];
    for (name, value) in folders() {
        words.push(format!("--setenv={name}={}", text(&value)?));
    }
    words.extend(["--".to_owned(), text(program.as_os_str())?]);
    for argument in arguments {
        // systemd reads `$` in an argument as a variable; `$$` is the character.
        words.push(text(argument)?.replace('$', "$$"));
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let output = commands.run("systemd-run", &words)?;
    if output.success {
        Ok(())
    } else {
        Err(unreachable(&output.stderr))
    }
}

/// The refusal of an uninstall whose user service manager cannot be reached: the units would be
/// left behind, to start the programs again.
fn unreachable(detail: &str) -> soyeht_cli::Error {
    invalid(format!(
        "The user service manager cannot be reached from here, so nothing was changed; run \
         `soyeht uninstall` from a terminal outside Soyeht. {}",
        detail.trim()
    ))
}

/// [`Manager::require_manager`] for both programs, refusing as [`unreachable`] says.
pub(super) fn require_manager(layout: &Layout, commands: &impl Commands) -> Result<()> {
    Manager::new(layout, commands)
        .require_manager(&Component::START_ORDER)
        .map_err(|error| match error {
            soyeht_service::Error::ManagerUnreachable(detail) => unreachable(&detail),
            error => error.into(),
        })
}

#[cfg(test)]
mod tests;
