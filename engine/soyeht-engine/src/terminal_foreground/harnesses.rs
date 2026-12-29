//! The terminal harnesses the engine knows by the program a terminal runs (ADR 0165).
//!
//! A harness is told by data, not by a branch per product. The table lists, for each one, the
//! command names it runs under and the install layouts its files live in; the rules below read
//! the program's executable path, `argv[0]` and, for a host program such as `node`, its script.
//! The shapes were measured on the real binaries (the spike): Claude Code runs a file named after
//! its version with `argv[0]` `claude`, Codex and OpenCode run a native file under the package
//! manager's folder with their own name as `argv[0]`, and Cursor Agent runs its bundled `node`
//! with `argv[0]` the path it was started by and its own script as the first argument.
//!
//! A program is a harness when one of these holds, and only these:
//!
//! 1. a file it runs (executable, or the script of a host program) sits in an install layout of
//!    the harness (`.local/share/cursor-agent/versions/`, `node_modules/@openai/codex/`, ...);
//! 2. `argv[0]` is the bare command name (the shell found it on the person's `PATH`);
//! 3. a file it runs (executable, `argv[0]`, or the script of a host program) is named like the
//!    command and the folder it is in is on the person's `PATH`. A harness installed with npm runs
//!    as `node <the link npm made in a PATH folder>`: the interpreter and the link as it was
//!    invoked, which is this rule applied to the script (measured on macOS and Linux).
//!
//! A binary named like a harness in a project folder is none of them. A wrong match only
//! mislabels an `agent.list` entry; it grants nothing.

use super::{
    package::{Packaged, is_version, split_at_layout},
    shared_server::SharedServer,
};
use crate::{
    agents::{naming, user_cli::Version},
    terminal_harness::GEMINI_HARNESS_ID,
};
use soyeht_platform::process::inspect::MAX_ARGUMENT_BYTES;
use soyeht_protocol::readiness::HARNESSES;
use soyeht_ptyd::wire::Program;

/// What a terminal harness is called, and how the engine tells that a program is it.
#[derive(PartialEq, Eq)]
pub(super) struct Known {
    /// The harness id of the registry, which the apps already know it by.
    pub(super) id: &'static str,
    /// The command names, lowercase and with no extension, that are this harness.
    pub(super) commands: &'static [&'static str],
    /// The install layouts: runs of folder names, lowercase and joined by `/`, that the path of
    /// this harness's file or script holds whole and in order. Of several npm packages
    /// (`node_modules/...`), the first is the one the install hint of the contract names; the
    /// others are older lines, still known when a person has one, and the packages a harness ships
    /// for each system, which come after its own (`package::system_ending`).
    pub(super) layouts: &'static [&'static str],
    /// The name it gives itself in the reports of its state (contract 05, section 3.1), for the
    /// harnesses seen to write them.
    pub(super) reports_as: Option<&'static str>,
    /// Whether it reports only when the terminal answers its question first (ADR 0211).
    pub(super) asks_first: bool,
    /// The server it shares between the panes it runs in, when it has one (ADR 0223).
    pub(super) shared_server: Option<SharedServer>,
}

impl Known {
    /// What the person calls it: the label of the registry, which the pickers show and panes are
    /// named after.
    pub(super) fn name(&self) -> &'static str {
        naming::builtin_label(self.id).unwrap_or(self.id)
    }
}

/// The registry's own id of the harness at `position` (the order of `readiness::HARNESSES`).
const fn registry_id(position: usize) -> &'static str {
    HARNESSES[position].id
}

pub(super) const KNOWN: [Known; 6] = [
    Known {
        id: registry_id(0),
        commands: &["claude"],
        layouts: &[
            ".local/share/claude/versions",
            "node_modules/@anthropic-ai/claude-code",
            "caskroom/claude-code",
        ],
        reports_as: Some("claude-code"),
        asks_first: true,
        shared_server: None,
    },
    Known {
        id: registry_id(1),
        commands: &["codex"],
        layouts: &[
            "caskroom/codex",
            "cellar/codex",
            "node_modules/@openai/codex",
            // One package for each system, whose native program runs in a project's own install.
            // The first was seen; the others are the names its own manifest gives them.
            "node_modules/@openai/codex-linux-x64",
            "node_modules/@openai/codex-darwin-arm64",
            "node_modules/@openai/codex-darwin-x64",
            "node_modules/@openai/codex-linux-arm64",
            "node_modules/@openai/codex-win32-arm64",
            "node_modules/@openai/codex-win32-x64",
            // Its own installer: a folder for each release, named with the system it is for.
            ".codex/packages/standalone/releases",
        ],
        reports_as: Some("codex"),
        asks_first: false,
        // The options, the addresses and the first release were read in its public source; the
        // server's command line was also seen (0.179.0, Linux).
        shared_server: Some(SharedServer {
            subcommand: "app-server",
            listens: "--listen",
            reached_at: &["unix://", "ws://"],
            without: "--no-daemon",
            without_since: Version::new(0, 156, 0),
        }),
    },
    Known {
        id: registry_id(2),
        commands: &["cursor-agent"],
        layouts: &[
            ".local/share/cursor-agent/versions",
            "appdata/local/cursor-agent",
        ],
        reports_as: None,
        asks_first: false,
        shared_server: None,
    },
    Known {
        id: registry_id(3),
        commands: &["opencode"],
        layouts: &[
            ".opencode/bin",
            "cellar/opencode",
            "cellar/opencode-v2",
            "caskroom/opencode",
            "node_modules/@opencode/cli",
            "node_modules/opencode-ai",
        ],
        reports_as: Some("opencode"),
        asks_first: false,
        shared_server: None,
    },
    Known {
        id: registry_id(4),
        commands: &["agy"],
        // A single native file that the installer puts in a folder on the `PATH`: the command
        // name (rules 2 and 3 above) tells it, and it has no layout of its own.
        layouts: &[],
        reports_as: Some("antigravity"),
        asks_first: true,
        shared_server: None,
    },
    // Not in the readiness table: no picker offers it (ADR 0192), a terminal can still run it.
    // Its shapes are those of the npm and Homebrew installs, not measured on a running one.
    Known {
        id: GEMINI_HARNESS_ID,
        commands: &["gemini"],
        layouts: &["cellar/gemini-cli", "node_modules/@google/gemini-cli"],
        reports_as: None,
        asks_first: false,
        shared_server: None,
    },
];

/// Systems on which a harness started by hand may be typed into (contract 29, section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl System {
    pub(crate) const CURRENT: Self = if cfg!(target_os = "linux") {
        Self::Linux
    } else if cfg!(target_os = "macos") {
        Self::MacOs
    } else if cfg!(windows) {
        Self::Windows
    } else {
        Self::Other
    };
}

/// `(harness_id, system)` pairs where typing into a hand-started harness is enabled.
const HAND_STARTED_ENABLED: &[(&str, System)] = &[
    (registry_id(0), System::Linux),
    (registry_id(0), System::MacOs),
    (registry_id(1), System::Linux),
    (registry_id(1), System::MacOs),
    (registry_id(1), System::Windows),
    (registry_id(3), System::Linux),
    (registry_id(3), System::MacOs),
    (registry_id(3), System::Windows),
    (registry_id(4), System::Linux),
    (registry_id(4), System::MacOs),
];

/// Whether typing into a hand-started `harness_id` is enabled on `system`.
pub(super) fn hand_started_enabled(harness_id: &str, system: System) -> bool {
    HAND_STARTED_ENABLED.contains(&(harness_id, system))
}

/// Programs a harness may be started through, or hosted by: they are looked through, never
/// taken for the harness. A shell is what a terminal pane runs; the others start a program for
/// it. The console host of a Windows pane is among them.
const LAUNCHERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "csh",
    "tcsh",
    "nu",
    "pwsh",
    "powershell",
    "cmd",
    "env",
    "sudo",
    "winpty",
    "conhost",
    "openconsole",
];

/// Programs that run a script file, whose first argument is then what is running.
const INTERPRETERS: &[&str] = &["node", "bun", "deno"];

/// A program that is a known harness.
pub(super) struct Matched<'a> {
    pub(super) known: &'static Known,
    pub(super) program: &'a Program,
    /// The file that is the harness: the script a host program runs, or the executable.
    file: &'a str,
    /// Whether it is such a script.
    is_script: bool,
    /// Whether a shell or launcher in the foreground group sits above this harness.
    pub(super) through_shell: bool,
}

impl Matched<'_> {
    /// The version the install path carries (`.../versions/2.1.325`, `Caskroom/codex/0.169.0/`),
    /// read from the path alone: no program is run to ask.
    pub(super) fn version(&self) -> Option<String> {
        let launched = self.program.arguments.first().map(String::as_str);
        [Some(self.file), launched]
            .into_iter()
            .flatten()
            .find_map(|path| version_after_layout(self.known, path))
    }

    /// The program as a file of an npm package, whose manifest says the version its path does not.
    pub(super) fn packaged(&self) -> Option<Packaged> {
        Packaged::of(self.known, self.program.pid, self.file, self.is_script)
    }
}

/// `C:\a\Codex.EXE` and `/a/codex` both read `codex`: the file name, in lowercase, without the
/// extension that names how the system runs it.
pub(super) fn command_name(path: &str) -> String {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".ps1", ".js", ".mjs", ".cjs"] {
        if let Some(stem) = name.strip_suffix(extension) {
            return stem.to_owned();
        }
    }
    name
}

/// The folder names of a path in lowercase, joined by `/` and with a `/` at each end, so that a
/// layout is found whole and never inside a longer name.
pub(super) fn folders(path: &str) -> String {
    let normal = path.replace('\\', "/").to_lowercase();
    let names: Vec<&str> = normal.split('/').filter(|name| !name.is_empty()).collect();
    format!("/{}/", names.join("/"))
}

/// The folder a file is in, as `folders` writes it, or `None` for a bare name.
fn folder_of(path: &str) -> Option<String> {
    let (folder, _) = path.rsplit_once(['/', '\\'])?;
    Some(folders(folder))
}

fn is_bare(path: &str) -> bool {
    !path.contains(['/', '\\'])
}

fn in_layout(known: &Known, path: &str) -> bool {
    let folders = folders(path);
    known
        .layouts
        .iter()
        .any(|layout| folders.contains(&format!("/{layout}/")))
}

/// The first argument that is not an option: the script an interpreter runs.
fn script_of(program: &Program) -> Option<&str> {
    program
        .arguments
        .iter()
        .skip(1)
        .map(String::as_str)
        .find(|argument| !argument.starts_with('-'))
}

/// The known harness that `program` is, if it is one. `on_path` says whether a folder (as
/// `folders` writes it) is on the person's `PATH`; it is asked only when the other rules did
/// not decide.
pub(super) fn identify<'a>(
    program: &'a Program,
    on_path: &dyn Fn(&str) -> bool,
) -> Option<Matched<'a>> {
    let launch = program.arguments.first().map(String::as_str);
    let executable = program.executable.as_deref();
    let places: Vec<&str> = [launch, executable].into_iter().flatten().collect();
    let matched = |known: &'static Known, file: &'a str| Matched {
        known,
        program,
        file,
        is_script: false,
        through_shell: false,
    };
    let file = executable.or(launch)?;
    if let Some(known) = KNOWN
        .iter()
        .find(|known| places.iter().any(|place| in_layout(known, place)))
    {
        return Some(matched(known, file));
    }
    let named = |known: &Known, place: &str| known.commands.contains(&command_name(place).as_str());
    // The shell found the command on the person's `PATH` and ran it under its bare name.
    if let Some(known) = launch.and_then(|launch| {
        KNOWN
            .iter()
            .find(|known| is_bare(launch) && named(known, launch))
    }) {
        return Some(matched(known, file));
    }
    // A file named like the command, in a folder of the person's `PATH`.
    if let Some(known) = KNOWN.iter().find(|known| {
        places.iter().any(|place| {
            named(known, place) && folder_of(place).is_some_and(|folder| on_path(&folder))
        })
    }) {
        return Some(matched(known, file));
    }
    // A host program runs the harness's script: `node` and the first argument that is a file.
    let host = command_name(executable?);
    if !INTERPRETERS.contains(&host.as_str()) {
        return None;
    }
    let script = script_of(program)?;
    KNOWN
        .iter()
        .find(|known| {
            in_layout(known, script)
                || (named(known, script)
                    && folder_of(script).is_some_and(|folder| on_path(&folder)))
        })
        .map(|known| Matched {
            is_script: true,
            ..matched(known, script)
        })
}

/// Whether `program` only starts other programs or hosts them (a shell, a console host), so the
/// harness may be among what it started.
fn is_launcher(program: &Program) -> bool {
    [
        program.executable.as_deref(),
        program.arguments.first().map(String::as_str),
    ]
    .into_iter()
    .flatten()
    .map(command_name)
    .any(|name| LAUNCHERS.contains(&name.as_str()))
}

/// The harness among the programs of a terminal, taken in tree order (a program before what it
/// started). It is the shallowest known harness reached from the first program only through
/// launchers: a harness's own children (its tool servers, its shell commands) are deeper and are
/// never taken, and a program that is neither a launcher nor a harness hides what it started.
pub(super) fn pick<'a>(
    programs: &'a [Program],
    on_path: &dyn Fn(&str) -> bool,
) -> Option<Matched<'a>> {
    let mut open: Vec<u32> = Vec::new();
    for program in programs {
        let reachable = program
            .parent_pid
            .is_none_or(|parent| open.contains(&parent));
        if !reachable {
            continue;
        }
        if let Some(mut matched) = identify(program, on_path) {
            matched.through_shell = program
                .parent_pid
                .is_some_and(|parent| open.contains(&parent));
            return Some(matched);
        }
        if is_launcher(program) {
            open.push(program.pid);
        }
    }
    None
}

/// How many parts after the install layout may hold the version (`.../versions/<version>`).
const PARTS_AFTER_LAYOUT: usize = 2;

/// The version an install layout carries: the part after the layout (or the one after that) that
/// reads `1.2.3`, `0.169.0` or `2026.09.02-c22c1a3` (three numbers joined by dots, then an
/// optional suffix after `-` or `+`). Only what follows the harness's own layout is read, so a
/// node manager's or another folder's version in the path is never taken for the harness's. A path
/// that was cut short (it is as long as the longest the supervisor keeps) and ends in the part is
/// not read: the part may be cut.
pub(super) fn version_after_layout(known: &Known, path: &str) -> Option<String> {
    let cut = path.len() >= MAX_ARGUMENT_BYTES;
    known.layouts.iter().find_map(|layout| {
        let (_, after) = split_at_layout(path, layout)?;
        let parts: Vec<&str> = after
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .collect();
        parts
            .iter()
            .enumerate()
            .take(PARTS_AFTER_LAYOUT)
            .find(|(index, part)| is_version(part) && !(cut && index + 1 == parts.len()))
            .map(|(_, part)| without_system(part).to_owned())
    })
}

/// `version` without the system a release's folder names after it (`0.179.0-aarch64-apple-darwin`).
fn without_system(version: &str) -> &str {
    ["-aarch64-", "-x86_64-"]
        .iter()
        .find_map(|system| version.split_once(system))
        .map_or(version, |(version, _)| version)
}

/// A program as the tests of this module and of its users spell one.
#[cfg(test)]
pub(super) fn sample(pid: u32, parent: Option<u32>, exe: &str, args: &[&str]) -> Program {
    Program {
        pid,
        parent_pid: parent,
        executable: Some(exe.into()),
        arguments: args.iter().map(|argument| (*argument).into()).collect(),
    }
}

#[cfg(test)]
mod tests;
