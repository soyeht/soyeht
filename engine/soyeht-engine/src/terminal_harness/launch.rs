//! How each harness is started in a terminal pane so that it tells Soyeht which session it is
//! (contract 28, section 3; ADR 0194, "How each harness tells its session").
//!
//! Every way here is per launch, in the program's arguments or environment or in a file of
//! Soyeht's own folder: nothing edits a file of the person's. A harness that can be given the id
//! of its session is given one; one with a hook gets a `SessionStart` hook that runs
//! `soyeht __session-hook`; one with neither writes a log of its own that names its conversation.

use crate::{
    agents::{
        auto_mode,
        hooks::{CLAUDE_HARNESS_ID, add_view_hooks, session_hook_line, terminal_hook_settings},
        mcp::{SERVER_NAME, terminal_command},
        state::Binding,
        user_cli::Version,
    },
    errors::{self, Result},
    npm_manifest,
    streak::{Streak, first_failure},
    terminal_foreground::without_shared_server,
};
use serde_json::{Value, json};
use soyeht_platform::{
    fs::{WriteMode, ensure_private_dir, write_atomic},
    log::{self, Failure as _},
};
use soyeht_protocol::handshake::{HOOK_TIMEOUT_SECONDS, PANE_BINDING_ENV};
use soyeht_ptyd::wire::GEMINI_SYSTEM_DEFAULTS_ENV;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

const CODEX: &str = "registry.codex-acp";
pub(crate) const GEMINI: &str = "registry.gemini";
const CURSOR: &str = "registry.cursor";
const OPENCODE: &str = "registry.opencode";
const ANTIGRAVITY: &str = "registry.antigravity-acp";

/// The folder of Soyeht's own files that a harness reads at its start: hook settings and plugins.
const HOOK_FILES: &str = "harness-hooks";
/// The folder of the files of one process: the log of a harness that names its conversation in one,
/// and the settings of a harness that is a script. They go when the pane closes.
pub(super) const LOG_FILES: &str = "harness-logs";
/// Whether the harnesses whose hook is one command line (they have no argument list to give) are
/// given it. The line is quoted for the shell each of them runs it through, which is proven on Unix
/// only: on Windows these panes start with no hook and are `unbound` until it is.
const LINE_HOOKS: bool = !cfg!(windows);
/// The most a hook of these harnesses may take, which is a `soyeht` call that answers at once.
const HOOK_TIMEOUT_MS: u64 = HOOK_TIMEOUT_SECONDS * 1_000;
/// The package Gemini CLI is installed as; its manifest says the release.
const GEMINI_PACKAGE: &str = "@google/gemini-cli";
const CLAUDE_PACKAGE: &str = "@anthropic-ai/claude-code";
/// The first Claude Code release with the hook of a turn that an API error ends.
const TURN_FAILURE_FROM: Version = Version::new(2, 1, 78);
/// The first Gemini CLI release that reads a system-defaults file only when the file and every
/// folder above it are root's, and warns about any other (ADR 0194, "Gemini CLI from 0.60.0").
const GEMINI_ROOT_OWNED_DEFAULTS: Version = Version::new(0, 60, 0);

/// What a harness is started with, after its program.
#[derive(Default)]
pub(super) struct Start {
    pub(super) args: Vec<String>,
    pub(super) env: BTreeMap<String, String>,
    /// The id of the session, when Soyeht chose it; the harness names its record by it.
    pub(super) session_id: String,
    /// The log the harness writes and the engine reads its conversation from.
    pub(super) log: String,
}

/// How a harness is told to say which session it is: one for each harness a terminal pane can
/// start.
#[derive(Clone, Copy)]
enum Way {
    Claude,
    Codex,
    Gemini,
    Cursor,
    Opencode,
    Antigravity,
}

/// Every harness a terminal pane can start, by its registry id.
const WAYS: [(&str, Way); 6] = [
    (CLAUDE_HARNESS_ID, Way::Claude),
    (CODEX, Way::Codex),
    (GEMINI, Way::Gemini),
    (CURSOR, Way::Cursor),
    (OPENCODE, Way::Opencode),
    (ANTIGRAVITY, Way::Antigravity),
];

fn way(harness: &str) -> Option<Way> {
    WAYS.iter()
        .find(|(id, _)| *id == harness)
        .map(|(_, way)| *way)
}

/// How Gemini CLI is told its session, which its release decides.
#[derive(Clone, Copy, Debug, PartialEq)]
enum GeminiWay {
    /// From 0.60.0 it is given the id of the session.
    Id,
    /// Before, by the hook of a system-defaults file.
    Hook,
    /// Not at all: the release cannot be told, or the hook cannot be given here.
    Untold,
}

/// [`GeminiWay`] of the `release` found, on a system where the hooks of one command line are
/// given (`line_hooks`) and where the machine has Gemini defaults of its own or not
/// (`defaults_taken`).
fn gemini_way(
    release: Option<Version>,
    line_hooks: bool,
    defaults_taken: impl FnOnce() -> bool,
) -> GeminiWay {
    match release {
        Some(release) if release >= GEMINI_ROOT_OWNED_DEFAULTS => GeminiWay::Id,
        Some(_) if line_hooks && !defaults_taken() => GeminiWay::Hook,
        _ => GeminiWay::Untold,
    }
}

/// Whether a harness started this way is told to say its session, on a system where the hooks
/// of one command line are given (`line_hooks`); for Gemini CLI, `gemini` says how it is told.
/// Where it is not, the pane starts with no hook and is `unbound`.
fn told(way: Way, line_hooks: bool, gemini: impl FnOnce() -> GeminiWay) -> bool {
    match way {
        Way::Claude | Way::Opencode | Way::Antigravity => true,
        Way::Codex | Way::Cursor => line_hooks,
        Way::Gemini => gemini() != GeminiWay::Untold,
    }
}

/// Whether a pane started with `harness` starts bound here. `program` gives the harness's own
/// program (a canonical path), looked for only when there is a way to tell the harness: a
/// harness this machine does not have starts nothing. It reads the disk.
pub(super) fn starts_bound(harness: &str, program: impl FnOnce() -> Option<PathBuf>) -> bool {
    way(harness).is_some_and(|way| {
        program().is_some_and(|program| {
            told(way, LINE_HOOKS, || {
                let release = installed_release(&program, GEMINI_PACKAGE);
                gemini_way(release, LINE_HOOKS, gemini_defaults_taken)
            })
        })
    })
}

/// The arguments and environment that make `harness`, installed as `program` (a canonical path),
/// tell its session, for the pane whose process is `instance_key`. A harness this does not know
/// has no way to be told, so no pane starts it. It reads the package of the program for its release
/// and writes the files of the launch, so it refuses a thread that holds the Core lock.
pub(super) fn start(
    data_directory: &Path,
    harness: &str,
    program: &Path,
    instance_key: &str,
    hook_binding: &Binding,
    tools: &Tools,
) -> Result<Start> {
    crate::disk_walk::refuse_under_lock("the preparation of a harness")
        .map_err(|refused| errors::internal(refused.to_string()))?;
    let Some(way) = way(harness) else {
        return Err(errors::harness_unavailable(
            "Harness has no session-scoped terminal hook integration",
        ));
    };
    match way {
        Way::Claude => claude(data_directory, program, instance_key, hook_binding, tools),
        Way::Codex => codex(data_directory, program, LINE_HOOKS, tools),
        Way::Gemini => gemini(data_directory, program),
        Way::Cursor => cursor(data_directory),
        Way::Opencode => Ok(opencode()),
        Way::Antigravity => antigravity(data_directory, instance_key),
    }
}

/// Whether the launch of `harness` gives it hooks that tell when a prompt is sent and when a turn
/// ends.
pub(crate) fn tells_turns(harness: &str) -> bool {
    harness == CLAUDE_HARNESS_ID || (LINE_HOOKS && harness == CODEX)
}

/// Whether `harness` answers a message with `soyeht message` from its own shell tool: Soyeht gave it
/// no message tools, as to any that the person started (`by_hand`), and it was seen to run the
/// command (contract 29, H6).
pub(crate) fn answers_by_command(harness: &str, by_hand: bool) -> bool {
    if cfg!(windows) {
        return harness == OPENCODE;
    }
    let without_tools = [OPENCODE, ANTIGRAVITY].contains(&harness);
    without_tools || (by_hand && harness == CLAUDE_HARNESS_ID)
}

/// The launches that went without a server they could have had: logged at the first and at each
/// change of reason, not at every pane.
static WITHOUT_SERVER: Mutex<Streak> = Mutex::new(Streak::once());

/// Logs that a launch goes without the Soyeht server, unless `streak` told this `reason` last.
/// Returns whether it did.
fn report_without_server(streak: &Mutex<Streak>, reason: &str) -> bool {
    let first = first_failure(streak, reason);
    if first {
        log::event("engine.terminal_tools_unavailable", &[("reason", reason)]);
    }
    first
}

/// What the machine has for the Soyeht server of a launch.
pub(super) struct Tools {
    /// The program and arguments of the server; `None` when it is not installed, or when the
    /// harness is one that is given no server.
    server: Option<(String, [String; 2])>,
    /// The file with which an administrator takes the servers of every Claude Code of the machine.
    claude_managed: PathBuf,
}

impl Tools {
    /// The tools this machine has for `harness`. `claude_managed` replaces the place of the
    /// administrator's file. A server that cannot be given is logged and left out: the harness
    /// runs without it.
    pub(super) fn of(
        data_directory: &Path,
        harness: &str,
        claude_managed: Option<PathBuf>,
    ) -> Self {
        let server = [CLAUDE_HARNESS_ID, CODEX]
            .contains(&harness)
            .then(|| terminal_command(data_directory))
            .and_then(|command| match command {
                Ok(server) => Some(server),
                Err(error) => {
                    let reason = format!("program:{}", error.failure_kind());
                    report_without_server(&WITHOUT_SERVER, &reason);
                    None
                }
            });
        Self {
            server,
            claude_managed: claude_managed.unwrap_or_else(claude_managed_servers),
        }
    }
}

fn is_batch_script(program: &Path) -> bool {
    program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

/// The settings file of one process, from the arguments it was started with: a script is given one
/// (see `claude`).
pub(super) fn settings_file(argv: &[String]) -> Option<&Path> {
    let at = argv.iter().position(|argument| argument == "--settings")?;
    let path = Path::new(argv.get(at + 1)?);
    path.parent()?.ends_with(LOG_FILES).then_some(path)
}

/// `--settings` carries the hooks, `--session-id` the id Soyeht chose, and `--mcp-config` the Soyeht
/// server, which is added to the person's own and inherits the pane's environment. `--mcp-config`
/// takes every word up to the next option, so it is never the last one. Where an administrator
/// manages the servers Claude Code refuses to start with the option, so the pane starts without the
/// server, as it does when the server is not installed. The hook of a failed turn is written only
/// for a release its package shows to have it: of one installed another way it is not known.
/// An argument of a script (`claude.cmd`, as npm installs it) may hold no quote, so a script is
/// given both as files.
fn claude(
    data_directory: &Path,
    program: &Path,
    instance_key: &str,
    hook_binding: &Binding,
    tools: &Tools,
) -> Result<Start> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut settings = terminal_hook_settings(data_directory, hook_binding)?;
    let turn_failure = installed_release(program, CLAUDE_PACKAGE)
        .is_some_and(|release| release >= TURN_FAILURE_FROM);
    add_view_hooks(&mut settings, data_directory, turn_failure)?;
    let script = is_batch_script(program);
    let mut args = Vec::new();
    let managed = defaults_taken(&tools.claude_managed);
    if managed && tools.server.is_some() {
        report_without_server(&WITHOUT_SERVER, "managed_servers");
    }
    if let Some((server, server_args)) = tools.server.as_ref().filter(|_| !managed) {
        let servers = claude_servers(server, server_args);
        let value = if script {
            hook_file(data_directory, "claude-mcp-config.json", &servers)?
        } else {
            servers.to_string()
        };
        args = vec!["--mcp-config".into(), value];
        settings["autoMode"] = auto_mode::setting();
    }
    let settings = if script {
        let folder = data_directory.join(LOG_FILES);
        json_file(folder, &format!("{instance_key}.json"), &settings)?
    } else {
        serde_json::to_string(&settings)
            .map_err(|_| errors::internal("Terminal hook settings could not be encoded"))?
    };
    args.extend([
        "--settings".into(),
        settings,
        "--session-id".into(),
        session_id.clone(),
    ]);
    Ok(Start {
        args,
        session_id,
        ..Start::default()
    })
}

/// Where Claude Code looks for the servers an administrator manages on this system.
fn claude_managed_servers() -> PathBuf {
    let folder = if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode"
    } else if cfg!(windows) {
        "C:\\Program Files\\ClaudeCode"
    } else {
        "/etc/claude-code"
    };
    Path::new(folder).join("managed-mcp.json")
}

/// The Soyeht server as the value of Claude Code's `--mcp-config`.
fn claude_servers(command: &str, args: &[String]) -> Value {
    let server = json!({"type":"stdio","command":command,"args":args});
    json!({"mcpServers":{SERVER_NAME:server}})
}

/// The events of Codex's hooks that tell Soyeht the session and the state of its question dialog.
const CODEX_HOOK_EVENTS: [&str; 5] = [
    "SessionStart",
    "PermissionRequest",
    "PostToolUse",
    "UserPromptSubmit",
    "Stop",
];

/// `-c` overrides one value of the configuration for this launch, and the hooks it gives are added
/// to the person's own (they are all run). Its hooks run only once the person has trusted them: the
/// first prompt of a session asks, once, and Codex keeps the answer. Its `SessionStart` runs when
/// the session's first prompt is sent. Where its hooks cannot be given (`hooks`), it still gets
/// what needs none, the Soyeht server.
///
/// Without its shared server the commands it runs have the binding of this pane and not that of the
/// first pane it was started in (ADR 0223).
fn codex(data_directory: &Path, program: &Path, hooks: bool, tools: &Tools) -> Result<Start> {
    let mut args = match &tools.server {
        Some((server, server_args)) => {
            let overrides = codex_server(server, server_args, is_batch_script(program));
            if overrides.is_none() {
                report_without_server(&WITHOUT_SERVER, "script_argument");
            }
            overrides.unwrap_or_default()
        }
        None => Vec::new(),
    };
    if hooks {
        let line = toml_string(&session_hook_line(data_directory, CODEX)?);
        args.extend(CODEX_HOOK_EVENTS.iter().flat_map(|event| {
            [
                "-c".to_owned(),
                format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={line}}}]}}]"),
            ]
        }));
    }
    // ignored: a path that cannot be canonicalized (such as in tests) is inspected as given
    let resolved = soyeht_platform::fs::canonicalize(program).unwrap_or_else(|_| program.into());
    args.extend(without_shared_server(CODEX, &resolved).map(str::to_owned));
    Ok(Start {
        args,
        ..Start::default()
    })
}

/// The events of Gemini CLI's hooks that tell Soyeht the session and the state of its question
/// dialog.
const GEMINI_HOOK_EVENTS: [&str; 5] = [
    "SessionStart",
    "Notification",
    "AfterTool",
    "AfterAgent",
    "BeforeAgent",
];

/// Gemini CLI before 0.60.0 reads its lowest-precedence settings, "system defaults", from the file
/// the environment names, and the hooks of every scope are put together, so these are added to the
/// person's and an administrator's. The enforced system settings are another file and scope and
/// are not touched. The variable also moves the place Gemini looks for the system-defaults file, so
/// a machine that has one (or the variable) leaves the pane unbound rather than lose it.
///
/// From 0.60.0 that file has to be root's, and no other per-launch place carries a hook, so the
/// session is given the id Soyeht chooses (`--session-id`) and no hook. A program whose release
/// cannot be told is given neither: it might warn about the file, or refuse the flag.
fn gemini(data_directory: &Path, program: &Path) -> Result<Start> {
    let release = installed_release(program, GEMINI_PACKAGE);
    match gemini_way(release, LINE_HOOKS, gemini_defaults_taken) {
        GeminiWay::Hook => {}
        GeminiWay::Id => {
            let session_id = uuid::Uuid::new_v4().to_string();
            return Ok(Start {
                args: vec!["--session-id".into(), session_id.clone()],
                session_id,
                ..Start::default()
            });
        }
        GeminiWay::Untold => {
            if release.is_none() {
                log::Line::new("engine.harness_release_unknown")
                    .field("harness", GEMINI)
                    .emit();
            }
            return Ok(Start::default());
        }
    }
    let handler = json!({
        "type":"command",
        "command":session_hook_line(data_directory, GEMINI)?,
        "timeout":HOOK_TIMEOUT_MS
    });
    let hooks: serde_json::Map<String, Value> = GEMINI_HOOK_EVENTS
        .iter()
        .map(|event| ((*event).to_owned(), json!([{"hooks":[handler.clone()]}])))
        .collect();
    let settings = json!({ "hooks": hooks });
    let path = hook_file(data_directory, "gemini-system-defaults.json", &settings)?;
    Ok(Start {
        env: BTreeMap::from([(GEMINI_SYSTEM_DEFAULTS_ENV.to_owned(), path)]),
        ..Start::default()
    })
}

/// The release of the npm package `package` that `program` is a file of: what the nearest manifest
/// above it that names the package says, or `<program's folder>/node_modules/<package>` when npm
/// installed a shim (`<dir>\name.cmd`) whose parents hold no manifest. `None` when neither names
/// the package or its manifest does not say. It reads a few small files and runs nothing.
fn installed_release(program: &Path, package: &str) -> Option<Version> {
    // ignored: a path that cannot be canonicalized (such as in tests) is inspected as given
    let program = soyeht_platform::fs::canonicalize(program).unwrap_or_else(|_| program.into());
    let named = |folder: &Path| match npm_manifest::read(folder) {
        Ok(manifest) => (manifest.name.as_deref() == Some(package)).then_some(manifest),
        // Most folders above a program have none.
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            npm_manifest::unread(&error);
            None
        }
    };
    let sibling = || named(&program.parent()?.join("node_modules").join(package));
    let manifest = program
        .ancestors()
        .skip(1)
        .find_map(named)
        .or_else(sibling)?;
    npm_manifest::was_read();
    manifest.version.as_deref().and_then(Version::parse)
}

/// Whether the machine already has a Gemini system-defaults file at the place the program looks for
/// it. The pane's process starts with a cleared environment, so the program never sees a variable
/// that moves that place: it is always the default one, whatever the engine was started with.
fn gemini_defaults_taken() -> bool {
    defaults_taken(&default_defaults_file())
}

fn defaults_taken(file: &Path) -> bool {
    file.exists()
}

/// Where Gemini CLI keeps its system defaults on this system, beside its system settings.
fn default_defaults_file() -> PathBuf {
    if cfg!(target_os = "macos") {
        "/Library/Application Support/GeminiCli/system-defaults.json".into()
    } else if cfg!(windows) {
        "C:\\ProgramData\\gemini-cli\\system-defaults.json".into()
    } else {
        "/etc/gemini-cli/system-defaults.json".into()
    }
}

/// `--plugin-dir` loads a plugin for this launch only, and a plugin carries hooks.
fn cursor(data_directory: &Path) -> Result<Start> {
    if !LINE_HOOKS {
        return Ok(Start::default());
    }
    let hooks = json!({
        "version":1,
        "hooks":{"sessionStart":[{"command":session_hook_line(data_directory, CURSOR)?}]}
    });
    let plugin = json!({
        "name":"soyeht-session",
        "version":"1.0.0",
        "description":"Tells Soyeht which chat a terminal pane runs."
    });
    hook_file(
        data_directory,
        "cursor-plugin/.cursor-plugin/plugin.json",
        &plugin,
    )?;
    let hooks = hook_file(data_directory, "cursor-plugin/hooks/hooks.json", &hooks)?;
    // The plugin is the folder two levels above its hooks file.
    let folder = Path::new(&hooks)
        .parent()
        .and_then(Path::parent)
        .and_then(Path::to_str)
        .ok_or_else(|| errors::internal("Plugin folder must be UTF-8"))?
        .to_owned();
    Ok(Start {
        args: vec!["--plugin-dir".into(), folder],
        ..Start::default()
    })
}

/// `--session` creates the session under the id it is given, which must begin with `ses_`.
fn opencode() -> Start {
    let simple = uuid::Uuid::new_v4().simple().to_string();
    let session_id = format!("ses_{}", &simple[..26]);
    Start {
        args: vec!["--session".into(), session_id.clone()],
        session_id,
        ..Start::default()
    }
}

/// Antigravity has no hook for the start of a session and no per-launch place for one; its
/// `--log-file` is per launch, and the log names the conversation the process works on.
fn antigravity(data_directory: &Path, instance_key: &str) -> Result<Start> {
    let folder = data_directory.join(LOG_FILES);
    ensure_private_dir(&folder)?;
    let log = folder
        .join(format!("{instance_key}.log"))
        .to_str()
        .ok_or_else(|| errors::internal("Harness log path must be UTF-8"))?
        .to_owned();
    Ok(Start {
        args: vec!["--log-file".into(), log.clone()],
        log,
        ..Start::default()
    })
}

fn hook_file(data_directory: &Path, relative: &str, content: &Value) -> Result<String> {
    json_file(data_directory.join(HOOK_FILES), relative, content)
}

/// Writes `content` as JSON to `relative` under `folder`, unless it is already there, and returns
/// the path as text.
fn json_file(mut folder: PathBuf, relative: &str, content: &Value) -> Result<String> {
    let path = folder.join(relative);
    // Every folder from the given one down is private, not only the last.
    ensure_private_dir(&folder)?;
    if let Some(inner) = Path::new(relative).parent() {
        for part in inner.components() {
            folder.push(part);
            ensure_private_dir(&folder)?;
        }
    }
    let bytes = serde_json::to_vec_pretty(content)
        .map_err(|_| errors::internal("Harness hook file could not be encoded"))?;
    if !matches!(std::fs::read(&path), Ok(existing) if existing == bytes) {
        write_atomic(&path, &bytes, WriteMode::OwnerOnly).map_err(errors::io)?;
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| errors::internal("Harness hook file path must be UTF-8"))
}

/// The Soyeht server as overrides of Codex's configuration, which join the person's own servers.
/// Codex gives a server an allowlist of its environment only, so `env_vars` names the binding.
/// A name of a table and a value for each key: the values are literal strings, which hold a
/// Windows path as it is and need no double quote.
///
/// Codex may be installed as a script on Windows (`script`), and the start of a script with a
/// double quote, a percent sign or a line break in an argument is refused. Folders that bring one
/// (`C:\Users\O'Brien`) leave the server out (`None`), so the pane starts as it did without it.
fn codex_server(command: &str, args: &[String], script: bool) -> Option<Vec<String>> {
    let args: Vec<String> = args.iter().map(|arg| toml_literal(arg)).collect();
    let overrides: Vec<String> = [
        ("command", toml_literal(command)),
        ("args", format!("[{}]", args.join(","))),
        ("env_vars", format!("[{}]", toml_literal(PANE_BINDING_ENV))),
    ]
    .into_iter()
    .flat_map(|(key, value)| {
        [
            "-c".to_owned(),
            format!("mcp_servers.{SERVER_NAME}.{key}={value}"),
        ]
    })
    .collect();
    let refused = |word: &String| word.contains(['"', '%', '\r', '\n']);
    (!script || !overrides.iter().any(refused)).then_some(overrides)
}

/// `text` as a TOML literal string, or as a basic one when it holds what a literal one cannot (a
/// single quote or a control character).
fn toml_literal(text: &str) -> String {
    if text.contains(|character: char| character == '\'' || character.is_control()) {
        toml_string(text)
    } else {
        format!("'{text}'")
    }
}

/// `text` as a TOML basic string.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            // The other control characters have no short escape in TOML.
            character if character.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", u32::from(character)));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
pub(super) mod tests;
