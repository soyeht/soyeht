//! The uninstall a window asks for before it quits (ADR 0118): `--detach` starts this command
//! again as a program of its own, which `--after PID` makes wait for the window to end, so that
//! nothing writes the data back while it is deleted. Nobody reads that program's output, so a
//! failure is shown in a message of the system.

use super::{
    Failure, LEFT_BEHIND, Options, SKIPPED, STILL_LISTED, app, complete, machines,
    notice::{self, Raised, Tone},
    open_windows, plan,
};
use crate::args::invalid;
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_platform::fs::OpenOptionsPrivateExt as _;
use soyeht_protocol::client_policy::{
    UNINSTALL_APP_LEFT, UNINSTALL_DONE_DELETED, UNINSTALL_DONE_KEPT, UNINSTALL_DONE_TITLE,
    UNINSTALL_FAILED, UNINSTALL_FAILED_TITLE, UNINSTALL_LEFT_BEHIND, UNINSTALL_LOG,
    UNINSTALL_MACHINES_LEFT, UNINSTALL_MACHINES_MAYBE_LEFT, UNINSTALL_MACHINES_MORE,
    UNINSTALL_OTHER_WINDOW, UNINSTALL_PARTLY, UNINSTALL_PARTLY_DATA, UNINSTALL_SKIPPED,
    UNINSTALL_STILL_LISTED, UNINSTALL_STILL_OPEN,
};
use soyeht_service::{Commands, Layout, System};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long the window is given to end after it asked to be uninstalled.
const APP_WAIT: Duration = Duration::from_secs(60);
/// How long a run handed over from a terminal waits before the terminal closes, so the person
/// can read what the command said.
pub(super) const READ_WAIT: Duration = Duration::from_secs(5);
/// How many times, a second apart, a run handed over from a terminal looks for an open window
/// before it goes on and is refused: the terminal is often shown in one.
pub(super) const WINDOW_LOOKS: u32 = 300;
const WINDOW_LOOK: Duration = Duration::from_secs(1);

/// The folder, in the person's own log folder, of the logs of the programs that uninstall for a
/// window or a terminal: outside the data they delete, and nobody else's. The name of their
/// transient unit starts with it too.
pub(super) const LOG_FOLDER: &str = "soyeht-next-uninstall";

/// The log of the program that waits for the process `after`, under the log folder `base`.
pub(super) fn log_file(base: &Path, profile: &str, after: u32) -> PathBuf {
    base.join(LOG_FOLDER).join(format!("{profile}-{after}.log"))
}

/// How the program a window started says how it ended.
pub(super) struct Telling<'a> {
    /// Its log. It stays after a run that did not finish or left something behind, after one that
    /// had something to say and could show no message, and after one where only a notification
    /// could say that something stayed; any other removes it.
    pub(super) log: &'a Path,
    /// False for a run at a terminal, which prints what it has to say.
    pub(super) alert: bool,
    /// The person typed the command in a terminal that has closed since: the run waits for it,
    /// and says how it ended even when there is nothing else to say.
    pub(super) handed: bool,
}

/// What a run of its own would refuse, checked while somebody can still be told.
pub(super) fn preflight(
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    base: &Path,
    executable: &Path,
) -> Result<()> {
    plan(layout, options, base)?;
    if options.remove_app {
        app::plan(layout, commands, base, executable)?;
    }
    Ok(())
}

/// The command line of the run that uninstalls once the process `after` has ended, with what
/// `options` ask. `log` is the log of a run handed over from a terminal.
pub(super) fn arguments(
    layout: &Layout,
    options: &Options,
    after: u32,
    log: Option<&Path>,
) -> Vec<OsString> {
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
    if let Some(log) = log {
        arguments.extend(["--log".into(), log.as_os_str().to_owned()]);
    }
    for name in &options.saved_machines {
        arguments.extend(["--saved-machine".into(), name.into()]);
    }
    if options.saved_more > 0 {
        let more = options.saved_more.to_string();
        arguments.extend(["--saved-more".into(), more.into()]);
    }
    arguments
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
    preflight(layout, commands, options, base, executable)?;
    let mut run = options.clone();
    if options.delete_data {
        // Read now: the window takes this computer off its machines once this command returns.
        // A file that cannot be read is one the window leaves every machine of.
        let saved = machines::paired(&layout.data).unwrap_or_else(|error| {
            soyeht_platform::log::failure("uninstall.machines_unreadable", &error);
            Vec::new()
        });
        let mut names = saved.into_iter().map(|machine| machine.name);
        run.saved_machines = names.by_ref().take(machines::NAMES_SAID).collect();
        run.saved_more = names.count();
    }
    let arguments = arguments(layout, &run, after, None);
    let arguments: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
    if layout.system != System::Windows
        && let Some(folder) = log.parent()
    {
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
    // How far it got: at a terminal it is printed and read there, and otherwise a message
    // shows it.
    let tell = |tone: Tone, title: &str, text: &str, if_notified: Option<&str>| {
        if telling.alert {
            notice::tell(commands, layout.system, tone, title, text, if_notified)
        } else {
            Raised::Dialog
        }
    };
    let failing = |text: &str| {
        keep_log(telling.log, text);
        let text = format!("{text}\n\n{UNINSTALL_LOG} {}", telling.log.display());
        tell(Tone::Problem, UNINSTALL_FAILED_TITLE, &text, None);
    };
    let waited = ended(after, APP_WAIT);
    // Looked at before anything here touches the data. The window took these off before it ended,
    // so a refusal from here on does not bring them back.
    let left = left_machines(layout, options);
    let refusing = |text: &str| match &left {
        Some(left) => failing(&format!("{text}\n\n{left}")),
        None => failing(text),
    };
    let said = |error: soyeht_cli::Error| match &left {
        Some(left) => invalid(format!("{error}. {left}")),
        None => error,
    };
    match waited {
        Ok(true) => {
            if telling.handed {
                commands.pause(READ_WAIT);
                wait_for_windows(layout, commands);
            }
        }
        Ok(false) => {
            refusing(UNINSTALL_STILL_OPEN);
            return Err(said(invalid(
                "The window is still open; nothing was changed",
            )));
        }
        Err(error) => {
            refusing(UNINSTALL_FAILED);
            return Err(said(error.into()));
        }
    }
    let no_question = |_: &Layout| Err(invalid("A detached uninstall asks nothing"));
    let done = complete(layout, commands, options, place, executable, no_question);
    // Where this run has no log open, what it prints at its end is lost: the reason goes there now.
    if layout.system == System::Windows
        && let Err(Failure::Unchanged(error) | Failure::Partly(error) | Failure::App(error, _)) =
            &done
    {
        keep_log(telling.log, &error.to_string());
    }
    match done {
        Ok(value) => {
            say_end(&value, options, telling, layout.profile.name, tell, failing);
            Ok(value)
        }
        Err(Failure::Unchanged(error)) => {
            refusing(UNINSTALL_FAILED);
            Err(said(error))
        }
        Err(failure @ Failure::OtherWindow(process)) => {
            refusing(&format!("{UNINSTALL_OTHER_WINDOW} {process}"));
            Err(said(failure.into_error()))
        }
        Err(Failure::Partly(error)) => {
            if options.delete_data {
                refusing(&format!("{UNINSTALL_PARTLY} {UNINSTALL_PARTLY_DATA}"));
            } else {
                refusing(UNINSTALL_PARTLY);
            }
            Err(said(error))
        }
        Err(Failure::App(error, mut stayed)) => {
            stayed.insert(0, UNINSTALL_APP_LEFT.to_owned());
            failing(&stayed.join("\n\n"));
            stayed.remove(0);
            Err(Failure::App(error, stayed).into_error())
        }
    }
}

/// What a report says stayed, in the words the person is told.
pub(super) fn stayed_of(value: &Value) -> Vec<String> {
    // The data is gone, and these name what stayed of it.
    let mut stayed = Vec::new();
    if let Some(left) = value[LEFT_BEHIND].as_array() {
        let left: Vec<&str> = left.iter().filter_map(Value::as_str).collect();
        stayed.push(format!("{UNINSTALL_LEFT_BEHIND} {}", left.join("; ")));
    }
    if let Some(skipped) = value[SKIPPED].as_str() {
        stayed.push(format!("{UNINSTALL_SKIPPED} {skipped}"));
    }
    if let Some(listed) = value[STILL_LISTED].as_array() {
        let listed: Vec<&str> = listed.iter().filter_map(Value::as_str).collect();
        let listed = said_names(&listed, 0);
        stayed.push(format!("{UNINSTALL_STILL_LISTED} {listed}"));
    }
    stayed
}

/// Says how a run that uninstalled ended, and drops its log when the person has what it would
/// tell them. `tell` shows a message and `failing` one of a run that did not do all of it.
fn say_end(
    value: &Value,
    options: &Options,
    telling: &Telling,
    profile: &str,
    tell: impl Fn(Tone, &str, &str, Option<&str>) -> Raised,
    failing: impl Fn(&str),
) {
    let mut stayed = stayed_of(value);
    let had_stayed = !stayed.is_empty();
    let warning = value["warning"].as_str();
    let app_kept = value["appKept"].as_str();
    if !had_stayed && (telling.handed || warning.is_some() || app_kept.is_some()) {
        stayed.push(done(options).to_owned());
    }
    stayed.extend(warning.map(str::to_owned));
    stayed.extend(app_kept.map(str::to_owned));
    if value[LEFT_BEHIND].is_array() {
        failing(&stayed.join("\n\n"));
        return;
    }
    let (tone, title) = if had_stayed {
        (Tone::Problem, UNINSTALL_FAILED_TITLE)
    } else {
        (Tone::Done, UNINSTALL_DONE_TITLE)
    };
    // A notification may vanish unread, so what stayed is kept in the log too.
    let log_line =
        (tone == Tone::Problem).then(|| format!("{UNINSTALL_LOG} {}", telling.log.display()));
    // A run a window asked for that removed everything says nothing anyone needs.
    let read = stayed.is_empty()
        || match tell(tone, title, &stayed.join("\n\n"), log_line.as_deref()) {
            Raised::Dialog => true,
            Raised::Notification => tone == Tone::Done,
            Raised::No => false,
        };
    if read {
        discard(telling.log);
    } else {
        keep_log(telling.log, &stayed.join("\n\n"));
    }
    forget_earlier(telling.log, profile);
}

/// Writes `details` into `log` when this run wrote nothing there: on Windows it runs without a log
/// open ([`super::handover::in_a_session`]).
fn keep_log(log: &Path, details: &str) {
    if fs::metadata(log).is_ok_and(|found| found.len() > 0) {
        return;
    }
    let written = log
        .parent()
        .map_or(Ok(()), |folder| {
            soyeht_platform::fs::ensure_private_dir(folder).map_err(io::Error::from)
        })
        .and_then(|()| {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .owner_only()
                .open_no_follow(log)
        })
        .and_then(|mut file| writeln!(file, "{details}"));
    if let Err(error) = written {
        soyeht_platform::log::failure("uninstall.log_not_written", &error);
    }
}

/// What a run that removed everything says of the data.
fn done(options: &Options) -> &'static str {
    if options.delete_data {
        UNINSTALL_DONE_DELETED
    } else {
        UNINSTALL_DONE_KEPT
    }
}

/// What a run that did not finish adds about the computers the window already took this one off:
/// the ones saved when it asked that are not saved now. Nothing when there were none; when the
/// file cannot be read now, which the log says, that some may be gone.
fn left_machines(layout: &Layout, options: &Options) -> Option<String> {
    let mut names: Vec<&str> = options.saved_machines.iter().map(String::as_str).collect();
    if names.is_empty() {
        return None;
    }
    let saved = match machines::paired(&layout.data) {
        Ok(saved) => saved,
        Err(error) => {
            soyeht_platform::log::failure("uninstall.machines_unreadable", &error);
            return Some(UNINSTALL_MACHINES_MAYBE_LEFT.to_owned());
        }
    };
    // How many are saved now that the names passed do not cover.
    let mut others = 0;
    for machine in &saved {
        match names.iter().position(|name| *name == machine.name) {
            Some(at) => drop(names.remove(at)),
            None => others += 1,
        }
    }
    let said = said_names(&names, options.saved_more.saturating_sub(others));
    (!said.is_empty()).then(|| format!("{UNINSTALL_MACHINES_LEFT} {said}"))
}

/// Machine names as a message says them: at most [`machines::NAMES_SAID`] of `names`, then how
/// many others there are, those of `names` and `more` that have no name here.
fn said_names(names: &[&str], more: usize) -> String {
    let said = &names[..names.len().min(machines::NAMES_SAID)];
    let more = more + names.len() - said.len();
    let said = said.join(", ");
    if more == 0 {
        return said;
    }
    let more = UNINSTALL_MACHINES_MORE.replace("{n}", &more.to_string());
    format!("{said} {more}").trim_start().to_owned()
}

/// Waits, at most [`WINDOW_LOOKS`] looks, for the person to close the windows of the profile.
/// What is still open, or cannot be looked for, is refused by the uninstall that follows.
fn wait_for_windows(layout: &Layout, commands: &impl Commands) {
    for _ in 0..WINDOW_LOOKS {
        match open_windows(layout, 0) {
            Ok(open) if !open.is_empty() => commands.pause(WINDOW_LOOK),
            // ignored: the uninstall looks again and says what it finds.
            _ => return,
        }
    }
}

/// After an uninstall at a terminal, which keeps no log of its own: one that left nothing behind
/// removes the logs, under `base`, that earlier runs kept.
pub(super) fn forget_after(report: &Value, base: &Path, profile: &str) {
    if report.get(LEFT_BEHIND).is_none() {
        forget_earlier(&log_file(base, profile, std::process::id()), profile);
    }
}

/// Removes the log and then its folder, when nothing else is in it.
pub(super) fn discard(log: &Path) {
    match fs::remove_file(log) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return soyeht_platform::log::failure("uninstall.log_not_removed", &error),
    }
    if let Some(folder) = log.parent() {
        remove_empty(folder);
    }
}

/// After an uninstall of `profile` that finished: removes the logs that its earlier runs kept,
/// and then the folder, when nothing else is in it. `log` is this run's, which stays or has been
/// removed by now.
pub(super) fn forget_earlier(log: &Path, profile: &str) {
    let Some(folder) = log.parent() else { return };
    // Only the folder of these logs is looked through: `--log` can name any file.
    if folder.file_name() != Some(OsStr::new(LOG_FOLDER)) {
        return;
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return soyeht_platform::log::failure("uninstall.log_not_removed", &error),
    };
    // ignored: an entry that cannot be listed is left where it is.
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        if path != log
            && is_log_of(&path, profile)
            && let Err(error) = fs::remove_file(&path)
        {
            soyeht_platform::log::failure("uninstall.log_not_removed", &error);
        }
    }
    remove_empty(folder);
}

/// Whether `path` is named as [`log_file`] names a log of `profile`.
fn is_log_of(path: &Path, profile: &str) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.strip_prefix(profile)?.strip_prefix('-'))
        .and_then(|name| name.strip_suffix(".log"))
        .is_some_and(|process| process.parse::<u32>().is_ok())
}

fn remove_empty(folder: &Path) {
    match fs::remove_dir(folder) {
        Ok(()) => {}
        // Gone already, or another run's log is still there.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) => {}
        Err(error) => soyeht_platform::log::failure("uninstall.log_not_removed", &error),
    }
}

#[cfg(test)]
mod tests;
