//! The server that a harness shares between every pane it runs in: how it is told, and how the
//! harness is started without it (contract 29, H6; ADR 0223). Which harness has one is data of
//! the table in [`super::harnesses`].

use super::{
    harnesses::{KNOWN, Known, command_name, version_after_layout},
    package::{Packaged, split_at_layout},
};
use crate::agents::user_cli::Version;
use soyeht_platform::{log, process::inspect::Program};
use std::path::Path;

/// The shared server of a harness, which has the environment of the pane that started it and runs
/// the commands of all of them.
#[derive(PartialEq, Eq)]
pub(super) struct SharedServer {
    /// The argument that makes the harness's own program a server.
    pub(super) subcommand: &'static str,
    /// The option of the server that says where it listens.
    pub(super) listens: &'static str,
    /// How the value starts when others can reach it. Without one of these it is the private
    /// server of the one program that started it, and has that program's environment.
    pub(super) reached_at: &'static [&'static str],
    /// The option that starts the harness without it.
    pub(super) without: &'static str,
    /// The first release that knows that option; an earlier one refuses to start with it.
    pub(super) without_since: Version,
    /// Where the harness's own installer keeps its releases, in the form of a layout of the
    /// table: the folder below it is named after the release.
    pub(super) releases: &'static str,
}

/// The shared server that a process was found to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SharedBy {
    /// What the harness is called.
    pub(crate) harness: &'static str,
    /// What the person types to start it without the server.
    pub(crate) private_command: String,
}

/// The harness whose shared server `program` is. Only the first few arguments of a program are
/// known (`inspect::MAX_ARGUMENTS`); the server was seen to have what tells it right after its
/// name.
pub(crate) fn shared_server(program: &Program) -> Option<SharedBy> {
    let (launch, arguments) = program.arguments.split_first()?;
    let places = [Some(launch.as_str()), program.executable.as_deref()];
    let names: Vec<String> = places.into_iter().flatten().map(command_name).collect();
    KNOWN.iter().find_map(|known| {
        let server = known.shared_server.as_ref()?;
        let command = names
            .iter()
            .find_map(|name| known.commands.iter().find(|command| *command == name))?;
        is_reachable_server(server, arguments).then(|| SharedBy {
            harness: known.name(),
            private_command: format!("{command} {}", server.without),
        })
    })
}

fn is_reachable_server(server: &SharedServer, arguments: &[String]) -> bool {
    let Some(at) = arguments
        .iter()
        .position(|argument| argument == server.subcommand)
    else {
        return false;
    };
    let options = &arguments[at + 1..];
    let address = options.iter().enumerate().find_map(|(index, option)| {
        match option.strip_prefix(server.listens)? {
            "" => options.get(index + 1).map(String::as_str),
            joined => joined.strip_prefix('='),
        }
    });
    address.is_some_and(|address| {
        let mut reached = server.reached_at.iter();
        reached.any(|start| address.starts_with(start))
    })
}

/// The option that starts the harness `id`, installed as `program` (a canonical path), without its
/// shared server; `None` when it has none, or when its release is not known to have the option. A
/// release that does not know it would refuse to start, so one that cannot be told is started as
/// the person would, and the engine then refuses the messages of its commands.
pub(crate) fn without_shared_server(id: &str, program: &Path) -> Option<&'static str> {
    let known = KNOWN.iter().find(|known| known.id == id)?;
    let server = known.shared_server.as_ref()?;
    let Some(release) = program
        .to_str()
        .and_then(|program| release_of(known, server, program))
    else {
        log::Line::new("engine.harness_release_unknown")
            .field("harness", id)
            .emit();
        return None;
    };
    (release >= server.without_since).then_some(server.without)
}

/// The release of a harness from where its program is: its path or, for an npm package, its
/// manifest. Nothing is run.
fn release_of(known: &'static Known, server: &SharedServer, program: &str) -> Option<Version> {
    let of_its_own = || {
        let (_, below) = split_at_layout(program, server.releases)?;
        let folder = below.split(['/', '\\']).find(|part| !part.is_empty())?;
        Version::parse(folder)
    };
    version_after_layout(known, program)
        .as_deref()
        .and_then(Version::parse)
        .or_else(of_its_own)
        .or_else(|| {
            // No process runs it yet. An npm install starts from the script its command leads to.
            let (pid, is_script) = (0, true);
            Version::parse(&Packaged::of(known, pid, program, is_script)?.told()?)
        })
}

#[cfg(test)]
mod tests;
