//! `soyeht uninstall`: stops and unregisters the engine and the supervisor of the profile, and
//! keeps the person's data unless `--delete-data` asks for it (ADR 0118). The project folders
//! inside the data stay even then, unless `--delete-projects` asks for them too;
//! `--list-projects` only says where they are and `--list-windows` which windows of the profile
//! are open. Like the service commands it never connects to the engine.
//!
//! A window that uninstalls itself adds `--detach --after PID` and, with `--remove-app`, has the
//! app's own files removed too (`detached`, `app`). Typed in a Soyeht terminal, which the
//! uninstall closes, the command hands the work to such a run itself (`handover`).

mod app;
mod detached;
mod handover;
mod machines;
mod notice;
mod power_helper;

use crate::{args::invalid, service_commands::report_uninstalled};
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::{
    client_policy::{UNINSTALL_OTHER_WINDOW, WINDOW_MARKS_FOLDER, WINDOW_MARKS_PROGRAM},
    profile::Profile,
};
use soyeht_service::{
    Commands, Component, Layout, MacAppData, Manager, ProjectFolders, Projects, Real, Removal,
    System, is_own_data, plan_removal, project_folders, remove_mac_app_data,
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

/// The field with the names of the paired machines that still list this computer.
const STILL_LISTED: &str = "stillListedOn";

/// The field that says why what a Mac keeps outside the data folder was left alone.
const SKIPPED: &str = "skipped";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Options {
    delete_data: bool,
    /// Delete the project folders with the data.
    delete_projects: bool,
    /// Only say where the project folders are.
    list_projects: bool,
    /// Only say which windows of the profile are open.
    list_windows: bool,
    yes: bool,
    /// Remove the app's own files after the uninstall.
    remove_app: bool,
    /// Start the uninstall as a program of its own and return.
    detach: bool,
    /// The window to wait for before anything changes.
    after: Option<u32>,
    /// The log of a run handed over from a terminal, whose person waits to be told how it ended.
    log: Option<PathBuf>,
    /// The names of the paired machines saved when a window asked, before it takes this computer
    /// off any: what the run after it says of them, if it has to refuse.
    saved_machines: Vec<String>,
    /// How many more were saved than the names passed.
    saved_more: usize,
}

fn parse(args: &[&str]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--delete-data" => options.delete_data = true,
            "--delete-projects" => options.delete_projects = true,
            "--list-projects" => options.list_projects = true,
            "--list-windows" => options.list_windows = true,
            "--yes" => options.yes = true,
            "--remove-app" => options.remove_app = true,
            "--detach" => options.detach = true,
            "--after" => {
                let pid = args.next().and_then(|pid| pid.parse().ok());
                options.after = Some(pid.ok_or_else(|| invalid("--after needs a process id"))?);
            }
            "--saved-more" => {
                let more = args.next().and_then(|more| more.parse().ok());
                options.saved_more = more.ok_or_else(|| invalid("--saved-more needs a number"))?;
            }
            "--saved-machine" => {
                let name = args
                    .next()
                    .ok_or_else(|| invalid("--saved-machine needs a name"))?;
                options.saved_machines.push((*name).to_owned());
            }
            "--log" => {
                let log = args.next().ok_or_else(|| invalid("--log needs a file"))?;
                options.log = Some(PathBuf::from(log));
            }
            other => return Err(invalid(format!("Unknown option: {other}"))),
        }
    }
    if options.list_projects || options.list_windows {
        let alone = Options {
            list_projects: options.list_projects,
            list_windows: options.list_windows,
            ..Options::default()
        };
        return if options == alone && !(options.list_projects && options.list_windows) {
            Ok(options)
        } else {
            Err(invalid(
                "--list-projects and --list-windows change nothing and take no other option",
            ))
        };
    }
    if options.delete_projects && !options.delete_data {
        return Err(invalid(
            "--delete-projects goes with --delete-data; pass both",
        ));
    }
    if options.yes && !options.delete_data {
        return Err(invalid("--yes confirms --delete-data; pass both"));
    }
    if options.log.is_some() && options.after.is_none() {
        return Err(invalid("--log goes with --after PID"));
    }
    if (!options.saved_machines.is_empty() || options.saved_more > 0) && options.after.is_none() {
        return Err(invalid("--saved-machine goes with --after PID"));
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
    if options.list_projects {
        return projects_of(&layout);
    }
    if options.list_windows {
        let windows = open_windows(&layout, 0)?;
        return Ok(json!({ "windows": windows }));
    }
    let base = soyeht_platform::dirs::data_base()
        .ok_or(soyeht_service::Error::Environment("the data folder"))?;
    let place = (base.as_path(), STOP_WAIT);
    let executable = std::env::current_exe()?;
    let logs = || {
        soyeht_platform::dirs::log_base()
            .ok_or(soyeht_service::Error::Environment("the log folder"))
    };
    let Some(after) = options.after else {
        let ask = |layout: &Layout| ask_on_terminal(layout, options.delete_projects);
        return match handover::current(&layout) {
            handover::Way::Stays => {
                let report = complete(&layout, &Real, &options, place, &executable, ask)
                    .map_err(Failure::into_error)?;
                if let Some(logs) = soyeht_platform::dirs::log_base() {
                    detached::forget_after(&report, &logs, profile.name);
                }
                Ok(report)
            }
            from => handover::hand_over(
                from,
                &layout,
                &Real,
                &options,
                (&base, &executable, &logs()?),
                (ask, io::stderr()),
                handover::in_a_session,
            ),
        };
    };
    let log = match &options.log {
        Some(log) => log.clone(),
        None => detached::log_file(&logs()?, profile.name, after),
    };
    if options.detach {
        // A window that was itself started from a terminal is in the supervisor's unit or job.
        return start_detached(
            handover::current(&layout),
            &layout,
            &Real,
            &options,
            (&base, &executable, &log),
            after,
            handover::in_a_session,
        );
    }
    let telling = detached::Telling {
        log: &log,
        // Someone who typed the command reads it where they typed it.
        alert: !io::stderr().is_terminal(),
        handed: options.log.is_some(),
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

/// Starts a detached uninstall unless this process is stuck inside the supervisor's Windows job.
fn start_detached(
    from: handover::Way,
    layout: &Layout,
    commands: &impl Commands,
    options: &Options,
    places: (&Path, &Path, &Path),
    after: u32,
    session: impl FnOnce(&Path, &[&OsStr], &Path) -> io::Result<()>,
) -> Result<Value> {
    if from == handover::Way::Stuck {
        return Err(invalid(handover::STUCK));
    }
    let (base, executable, log) = places;
    let spawn = |program: &Path, arguments: &[&OsStr], log: &Path| match from {
        handover::Way::Unit => {
            handover::in_a_unit(commands, after, program, arguments, log).map_err(io::Error::other)
        }
        _ => session(program, arguments, log),
    };
    detached::start(layout, commands, options, base, executable, log, spawn)
}

/// The report of `--list-projects`: the `projects` folder when something of the person's is in
/// it, and how many folders it holds.
fn projects_of(layout: &Layout) -> Result<Value> {
    let found = project_folders(&layout.data)?;
    Ok(json!({ "projects": found.map(|found| json!({
        "path": found.path.display().to_string(),
        "folders": found.folders,
    })) }))
}

/// Which part of [`complete`] did not work, which a window's uninstall tells the person.
#[derive(Debug)]
enum Failure {
    /// Nothing was changed.
    Unchanged(soyeht_cli::Error),
    /// Nothing was changed: the window of this process is open.
    OtherWindow(u32),
    /// The uninstall had begun: a service may be unregistered and some of the data gone.
    Partly(soyeht_cli::Error),
    /// The services and the data are as asked, and the app's own files are still there. With
    /// it, what else stayed, as the report would have said it.
    App(soyeht_cli::Error, Vec<String>),
}

impl Failure {
    fn into_error(self) -> soyeht_cli::Error {
        match self {
            Self::App(error, stayed) if !stayed.is_empty() => {
                invalid(format!("{error}. {}", stayed.join(" ")))
            }
            Self::Unchanged(error) | Self::Partly(error) | Self::App(error, _) => error,
            Self::OtherWindow(process) => invalid(format!("{UNINSTALL_OTHER_WINDOW} {process}")),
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
    // The services are stopped, so a Mac's power helper has let go: now it goes, and its
    // registration, before the app that holds both does.
    if layout.system == System::Macos {
        report_left(
            &mut result,
            power_helper::forget(layout, commands, executable),
        );
    }
    let (removed, app_kept) = match &app {
        Some(app) => app
            .remove(layout, place.0, commands)
            .map_err(|error| Failure::App(error, detached::stayed_of(&result)))?,
        None => (false, None),
    };
    result["appRemoved"] = json!(removed);
    if let Some(kept) = app_kept {
        result["appKept"] = json!(kept);
    }
    Ok(result)
}

/// Adds what else stayed to what the report names as left behind.
fn report_left(report: &mut Value, more: Vec<String>) {
    if more.is_empty() {
        return;
    }
    let mut left = report[LEFT_BEHIND].as_array().cloned().unwrap_or_default();
    left.extend(more.into_iter().map(Value::String));
    report[LEFT_BEHIND] = Value::Array(left);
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
    let removal = plan(layout, options, base).map_err(Failure::Unchanged)?;
    // Decided before anything is deleted: a link that is gone cannot be followed.
    let own_data = is_own_data(layout, base);
    let manager = Manager::new(layout, commands);
    confirm(layout, options, ask).map_err(Failure::Unchanged)?;
    refuse_other_windows(layout, options)?;
    let unseen = manager
        .uninstall(&Component::START_ORDER)
        .map_err(Failure::partly)?;
    // Read before the data goes: the file is in it.
    let paired = options.delete_data.then(|| machines::paired(&layout.data));
    let (mut deleted, mut projects_kept) = (false, None);
    if let Some(removal) = removal {
        let kept = removal.execute(wait).map_err(Failure::partly)?;
        projects_kept = kept.map(|path| path.display().to_string());
        deleted = true;
    }
    // The Mac app keeps its settings and its web panes' storage outside the data directory. What
    // stays of it goes in the report: the data is gone by now.
    let mut app = MacAppData::default();
    let mut listed = Vec::new();
    if let Some(found) = paired {
        let found = found
            .map_err(|error| {
                app.left.push(format!(
                    "the saved machines could not be read ({}), so a paired machine may still list \
                     this computer",
                    error.kind()
                ));
            })
            .ok(); // ignored: reported just above.
        let ids: Option<Vec<String>> = found
            .as_ref()
            .map(|found| found.iter().map(|machine| machine.id.clone()).collect());
        listed = found
            .as_ref()
            .into_iter()
            .flatten()
            .map(|machine| machine.name.clone())
            .collect();
        let mac = remove_mac_app_data(layout, base, own_data, commands, ids.as_deref());
        if !mac.failed_machines.is_empty()
            && let Some(saved) = found
        {
            let remaining: Vec<_> = saved
                .into_iter()
                .filter(|machine| mac.failed_machines.contains(&machine.id))
                .collect();
            if !remaining.is_empty()
                && let Err(error) = machines::keep_failed(&layout.data, &remaining)
            {
                soyeht_platform::log::failure("uninstall.machines_not_kept", &error);
            }
        }
        app.left.extend(mac.left);
        app.skipped = mac.skipped;
    }
    if layout.system == System::Linux {
        let temporary = commands.temporary_folders();
        app.left.extend(app::forget_extracted(&temporary));
    }
    let mut result =
        report_uninstalled(&manager, &Component::START_ORDER, unseen).map_err(Failure::partly)?;
    result["dataDeleted"] = json!(deleted);
    if let Some(kept) = projects_kept {
        result["projectsKept"] = json!(kept);
    }
    if !listed.is_empty() {
        result[STILL_LISTED] = json!(listed);
    }
    if let Some(skipped) = app.skipped {
        result[SKIPPED] = json!(skipped);
    }
    if !app.left.is_empty() {
        result[LEFT_BEHIND] = json!(app.left);
    }
    Ok(result)
}

/// Refuses while a window of the profile is open: it would start the programs again and write the
/// data back. The window that asked, `--after`, has ended by now. It is looked for last, so that a
/// window opened while the person was answering is seen.
fn refuse_other_windows(layout: &Layout, options: &Options) -> std::result::Result<(), Failure> {
    let asked_by = options.after.unwrap_or_default(); // No window has the id 0.
    let open = open_windows(layout, asked_by).map_err(Failure::unchanged)?;
    open.first()
        .map_or(Ok(()), |process| Err(Failure::OtherWindow(*process)))
}

/// The open windows of the profile other than `except`. The window of Linux and Windows and the
/// Mac app are the programs that mark one.
fn open_windows(layout: &Layout, except: u32) -> io::Result<Vec<u32>> {
    let programs = [WINDOW_MARKS_PROGRAM, layout.profile.mac_app_name];
    soyeht_platform::fs::open_windows(&window_marks(layout), except, &programs)
}

/// Where the open windows of the profile are marked.
fn window_marks(layout: &Layout) -> PathBuf {
    layout.data.join(WINDOW_MARKS_FOLDER)
}

/// The deletion the options ask for, checked and not yet run.
fn plan(layout: &Layout, options: &Options, base: &Path) -> Result<Option<Removal>> {
    if !options.delete_data {
        return Ok(None);
    }
    let projects = if options.delete_projects {
        Projects::Delete
    } else {
        Projects::Keep
    };
    Ok(plan_removal(layout, base, projects)?)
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
fn ask_on_terminal(layout: &Layout, delete_projects: bool) -> Result<String> {
    if !io::stdin().is_terminal() {
        return Err(invalid(
            "--delete-data asks for confirmation on a terminal; pass --yes to confirm without one",
        ));
    }
    let profile = layout.profile.name;
    let projects = project_folders(&layout.data)?;
    let projects = projects_sentence(projects.as_ref(), delete_projects);
    write!(io::stderr(), "{}", warning(layout, profile, &projects))?;
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer)
}

/// What happens to the project folders, when there are any.
fn projects_sentence(projects: Option<&ProjectFolders>, delete: bool) -> String {
    let Some(ProjectFolders { path, folders }) = projects else {
        return String::new();
    };
    let path = path.display();
    if delete {
        format!(
            " It also deletes the project folders Soyeht made in {path}, with the files in them \
             (folders there: {folders})."
        )
    } else {
        format!(
            " The project folders Soyeht made in {path} stay (folders there: {folders}; \
             --delete-projects deletes them too)."
        )
    }
}

/// What the person is about to lose, and how to say yes.
fn warning(layout: &Layout, profile: &str, projects: &str) -> String {
    let outside = if layout.system == System::Macos {
        " On this Mac it also deletes the app's settings and the logins of its web panes, and \
         the saved voice provider keys, which stay while the other profile has data, and the access \
         to its paired machines (quit the app first)."
    } else {
        ""
    };
    format!(
        "This deletes the Soyeht data of the {profile} profile (workspaces, transcripts, \
         settings, logs and everything else Soyeht saved there) in {}.{projects}{outside}\n\
         It cannot be undone. Type the profile name \
         ({profile}) to confirm: ",
        layout.data.display()
    )
}

#[cfg(test)]
mod tests;
