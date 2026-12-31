//! `soyeht service`: registering the engine and its supervisor with the system's service manager
//! (ADR 0114). These commands never connect to the engine, which may not be running.

use crate::args::{Flags, invalid};
use serde_json::{Value, json};
use soyeht_cli::Result;
use soyeht_protocol::{
    profile::Profile,
    service_report::{ServiceReport, ServiceState},
};
use soyeht_service::{
    Commands, Component, Definition, Layout, Manager, Real, Status, System, render,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub fn execute(profile: &'static Profile, directory: PathBuf, args: &[String]) -> Result<Value> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["render", rest @ ..] => render_text(rest),
        ["install", rest @ ..] => {
            let flags = Flags::parse(rest, &["--component", "--programs"])?;
            let programs = match flags.get("--programs") {
                Some(programs) => PathBuf::from(programs),
                None => own_folder()?,
            };
            let components = components(&flags)?;
            let layout = Layout::current(profile, directory)?;
            let manager = Manager::new(&layout, &Real);
            manager.install(&programs, &components)?;
            report(&manager, &components)
        }
        ["status", rest @ ..] => {
            let flags = Flags::parse(rest, &["--component", "--programs"])?;
            let components = components(&flags)?;
            let layout = Layout::current(profile, directory)?;
            let manager = Manager::new(&layout, &Real);
            let mut result = status_report(&manager, layout.system, &components)?;
            if let Some(programs) = flags.get("--programs") {
                add_current(&manager, &mut result, Path::new(programs))?;
            }
            Ok(result)
        }
        [action @ ("uninstall" | "start" | "stop"), rest @ ..] => {
            let flags = Flags::parse(rest, &["--component"])?;
            let components = components(&flags)?;
            let layout = Layout::current(profile, directory)?;
            let manager = Manager::new(&layout, &Real);
            match *action {
                "uninstall" => {
                    let unseen = manager.uninstall(&components)?;
                    return report_uninstalled(&manager, &components, unseen);
                }
                "start" => manager.start(&components)?,
                _ => manager.stop(&components)?,
            }
            report(&manager, &components)
        }
        _ => Err(invalid(
            "Expected service install, uninstall, start, stop, status or render",
        )),
    }
}

/// The folder of this program, where a release keeps the engine and the supervisor beside it.
fn own_folder() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    executable
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| invalid("The folder of this program is unknown; pass --programs"))
}

/// The component the flag names, or both.
fn components(flags: &Flags) -> Result<Vec<Component>> {
    match flags.get("--component") {
        None => Ok(Component::START_ORDER.to_vec()),
        Some(name) => Component::parse(name)
            .map(|component| vec![component])
            .ok_or_else(|| invalid("--component must be engine or ptyd")),
    }
}

/// What the system says about each component. No answer is an error, never a no — except on
/// Windows when `schtasks` confirmed the task exists and only PowerShell did not answer whether
/// it runs: then `registered` is true, `running` comes from the singleton lock, and the reason is
/// surfaced as a warning.
fn status_report(
    manager: &Manager<'_, impl Commands>,
    system: System,
    components: &[Component],
) -> Result<Value> {
    let mut warning = None;
    let mut statuses = Vec::new();
    for component in reported(components) {
        let status = match manager.status(component) {
            Ok(status) => status,
            Err(error @ soyeht_service::Error::ManagerUnreachable(_))
                if system == System::Windows =>
            {
                warning.get_or_insert_with(|| first_line(&error));
                Status {
                    registered: true,
                    ..manager.seen(component)
                }
            }
            Err(error) => return Err(error.into()),
        };
        statuses.push(status);
    }
    written(statuses, warning)
}

/// The report that closes a command that worked. A service manager that does not say how things
/// are now does not undo the command: the report is then what the app's own files say, with the
/// reason as its warning.
pub(crate) fn report(
    manager: &Manager<'_, impl Commands>,
    components: &[Component],
) -> Result<Value> {
    let mut warning = None;
    let statuses = reported(components)
        .map(|component| {
            manager.status(component).unwrap_or_else(|error| {
                warning.get_or_insert_with(|| after_the_command(&error));
                manager.seen(component)
            })
        })
        .collect();
    written(statuses, warning)
}

/// What a report warns of when unit files were removed with no service manager to tell.
const UNSEEN_UNITS: &str = "the command worked; the user service manager cannot be reached from \
     here, so the unit files and their links were removed, and the manager drops the units when it \
     next starts";

/// [`report`] of an uninstall, which says so when `unseen`
/// (what [`Manager::uninstall`] answered).
pub(crate) fn report_uninstalled(
    manager: &Manager<'_, impl Commands>,
    components: &[Component],
    unseen: bool,
) -> Result<Value> {
    let mut result = report(manager, components)?;
    if unseen {
        result["warning"] = serde_json::json!(UNSEEN_UNITS);
    }
    Ok(result)
}

/// One line: a tool can print a page.
fn first_line(error: &soyeht_service::Error) -> String {
    error
        .to_string()
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn after_the_command(error: &soyeht_service::Error) -> String {
    format!("the command worked; {}", first_line(error))
}

fn reported(components: &[Component]) -> impl Iterator<Item = Component> {
    Component::START_ORDER
        .into_iter()
        .filter(|component| components.contains(component))
}

fn written(statuses: Vec<Status>, warning: Option<String>) -> Result<Value> {
    let services = statuses
        .into_iter()
        .map(|status| ServiceState {
            component: status.component.name().to_owned(),
            name: status.name.to_owned(),
            registered: status.registered,
            running: status.running,
            current: None,
        })
        .collect();
    // The window of the Linux and Windows app reads this with the same type.
    serde_json::to_value(ServiceReport { services, warning })
        .map_err(|_| invalid("The report of the services could not be written"))
}

/// Adds `"current"` to each service of a status report: whether its definition is exactly what
/// `install --programs PROGRAMS` would write (contract 13, section 3).
fn add_current(
    manager: &Manager<'_, impl Commands>,
    result: &mut Value,
    programs: &Path,
) -> Result<()> {
    if let Some(services) = result["services"].as_array_mut() {
        for service in services {
            let component = service["component"]
                .as_str()
                .and_then(Component::parse)
                .ok_or_else(|| invalid("The report names a component that does not exist"))?;
            service["current"] = json!(manager.is_current(programs, component)?);
        }
    }
    Ok(())
}

/// `service render`: the text of a service file for values given on the command line, without
/// touching the system. The scripts that start disposable services for tests use it, so that no
/// script keeps a second copy of what a service file says.
fn render_text(args: &[&str]) -> Result<Value> {
    let (options, command) = match args.iter().position(|arg| *arg == "--") {
        Some(split) => (&args[..split], &args[split + 1..]),
        None => return Err(invalid("service render needs -- and then the program")),
    };
    let (program, arguments) = command
        .split_first()
        .ok_or_else(|| invalid("service render needs a program after --"))?;
    let mut system = None;
    let mut definition = Definition {
        name: String::new(),
        description: String::new(),
        program: (*program).to_owned(),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        environment: BTreeMap::new(),
        log: None,
        files: Vec::new(),
        after: None,
        user: None,
        // A disposable service (what this command is for) belongs to no app.
        app: None,
    };
    let mut options = options.iter();
    while let Some(flag) = options.next() {
        let value = options
            .next()
            .ok_or_else(|| invalid(format!("Missing value for {flag}")))?;
        match *flag {
            "--system" => {
                system = Some(System::parse(value).ok_or_else(|| invalid("Unknown --system"))?);
            }
            "--name" => definition.name = (*value).to_owned(),
            "--description" => definition.description = (*value).to_owned(),
            "--log" => definition.log = Some((*value).to_owned()),
            "--after" => definition.after = Some((*value).to_owned()),
            "--user" => definition.user = Some((*value).to_owned()),
            "--env" => {
                let (name, text) = value
                    .split_once('=')
                    .ok_or_else(|| invalid("--env takes KEY=VALUE"))?;
                definition
                    .environment
                    .insert(name.to_owned(), text.to_owned());
            }
            other => return Err(invalid(format!("Unknown option: {other}"))),
        }
    }
    let system = system.ok_or_else(|| invalid("Missing required option: --system"))?;
    Ok(json!({ "text": render(system, &definition)? }))
}

#[cfg(test)]
mod tests;
