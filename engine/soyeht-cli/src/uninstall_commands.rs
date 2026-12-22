//! `soyeht uninstall`: stops and unregisters the engine and the supervisor of the profile, and
//! keeps the person's data unless `--delete-data` asks for it (ADR 0118). The project folders
//! inside the data stay even then, unless `--delete-projects` asks for them too;
//! `--list-projects` only says where they are. Like the service commands it never connects to the
//! engine.
//!
//! A window that uninstalls itself adds `--detach --after PID` and, with `--remove-app`, has the
//! app's own files removed too (`detached`, `app`).

mod app;
mod detached;
mod notice;

use crate::{args::invalid, service_commands::report};
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::profile::Profile;
use soyeht_service::{
    Commands, Component, Layout, MacAppData, Manager, ProjectFolders, Projects, Real, Removal,
    System, plan_removal, project_folders, remove_mac_app_data,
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

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    delete_data: bool,
    /// Delete the project folders with the data.
    delete_projects: bool,
    /// Only say where the project folders are.
    list_projects: bool,
    yes: bool,
    /// Remove the app's own files after the uninstall.
    remove_app: bool,
    /// Start the uninstall as a program of its own and return.
    detach: bool,
    /// The window to wait for before anything changes.
    after: Option<u32>,
}

fn parse(args: &[&str]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--delete-data" => options.delete_data = true,
            "--delete-projects" => options.delete_projects = true,
            "--list-projects" => options.list_projects = true,
            "--yes" => options.yes = true,
            "--remove-app" => options.remove_app = true,
            "--detach" => options.detach = true,
            "--after" => {
                let pid = args.next().and_then(|pid| pid.parse().ok());
                options.after = Some(pid.ok_or_else(|| invalid("--after needs a process id"))?);
            }
            other => return Err(invalid(format!("Unknown option: {other}"))),
        }
    }
    if options.list_projects {
        let alone = Options {
            list_projects: true,
            ..Options::default()
        };
        return if options == alone {
            Ok(options)
        } else {
            Err(invalid(
                "--list-projects changes nothing and takes no other option",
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
    let base = soyeht_platform::dirs::data_base()
        .ok_or(soyeht_service::Error::Environment("the data folder"))?;
    let place = (base.as_path(), STOP_WAIT);
    let executable = std::env::current_exe()?;
    if let Some(after) = options.after {
        let logs = soyeht_platform::dirs::log_base()
            .ok_or(soyeht_service::Error::Environment("the log folder"))?;
        let log = detached::log_file(&logs, profile.name, after);
        if options.detach {
            let spawn = |program: &Path, arguments: &[&OsStr], log: &Path| {
                // Started away from the folders it deletes.
                let folder = std::env::temp_dir();
                soyeht_platform::process::detached::spawn_detached_in(
                    &folder, program, arguments, log,
                )
                .map(drop)
            };
            return detached::start(&layout, &Real, &options, &base, &executable, &log, spawn);
        }
        let ended = soyeht_platform::process::wait_for_exit;
        let telling = detached::Telling {
            log: &log,
            // Someone who typed the command reads it where they typed it.
            alert: !io::stderr().is_terminal(),
        };
        return detached::run(
            &layout,
            &Real,
            &options,
            place,
            &executable,
            ended,
            &telling,
        );
    }
    complete(
        &layout,
        &Real,
        &options,
        place,
        &executable,
        |layout: &Layout| ask_on_terminal(layout, options.delete_projects),
    )
    .map_err(Failure::into_error)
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

/// Which half of [`complete`] did not work, which a window's uninstall tells the person.
#[derive(Debug)]
enum Failure {
    Uninstall(soyeht_cli::Error),
    /// The services and the data are as asked, and the app's own files are still there.
    App(soyeht_cli::Error),
}

impl Failure {
    fn into_error(self) -> soyeht_cli::Error {
        match self {
            Self::Uninstall(error) | Self::App(error) => error,
        }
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
        app::plan(layout, commands, place.0, executable).map_err(Failure::Uninstall)?
    } else {
        None
    };
    let mut result =
        uninstall(layout, commands, options, place, ask).map_err(Failure::Uninstall)?;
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
) -> Result<Value> {
    let (base, wait) = place;
    let removal = plan(layout, options, base)?;
    if options.delete_data && !options.yes {
        let answer = ask(layout)?;
        if !confirms(&answer, layout.profile.name) {
            return Err(invalid("Not confirmed; nothing was changed"));
        }
    }
    let manager = Manager::new(layout, commands);
    manager.uninstall(&Component::START_ORDER)?;
    let (mut deleted, mut projects_kept) = (false, None);
    if let Some(removal) = removal {
        removal.execute(wait)?;
        deleted = true;
        projects_kept = removal
            .projects_kept()
            .map(|path| path.display().to_string());
    }
    // The Mac app keeps its settings and its web panes' storage outside the data directory. What
    // stays of it goes in the report: the data is gone by now.
    let app = if options.delete_data {
        remove_mac_app_data(layout, base, commands)
    } else {
        MacAppData::default()
    };
    let mut result = report(&manager, &Component::START_ORDER)?;
    result["dataDeleted"] = json!(deleted);
    if let Some(kept) = projects_kept {
        result["projectsKept"] = json!(kept);
    }
    if let Some(skipped) = app.skipped {
        result[SKIPPED] = json!(skipped);
    }
    if !app.left.is_empty() {
        result[LEFT_BEHIND] = json!(app.left);
    }
    Ok(result)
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
            " It also deletes the {folders} project folders Soyeht made in {path}, with the \
             files in them."
        )
    } else {
        format!(
            " The {folders} project folders Soyeht made in {path} stay (--delete-projects \
             deletes them too)."
        )
    }
}

/// What the person is about to lose, and how to say yes.
fn warning(layout: &Layout, profile: &str, projects: &str) -> String {
    let outside = if layout.system == System::Macos {
        " On this Mac it also deletes the app's settings, the logins of its web panes and the \
         saved voice provider keys (quit the app first)."
    } else {
        ""
    };
    format!(
        "This deletes the Soyeht data of the {profile} profile (workspaces, transcripts, \
         settings and logs) in {}.{projects}{outside}\nIt cannot be undone. Type the profile name \
         ({profile}) to confirm: ",
        layout.data.display()
    )
}

#[cfg(test)]
mod tests;
