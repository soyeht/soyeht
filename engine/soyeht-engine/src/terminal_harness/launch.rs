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
    streak::{Streak, first_failure},
};
use serde_json::{Value, json};
use soyeht_platform::{
    fs::{WriteMode, ensure_private_dir, write_atomic},
    log::{self, Failure as _},
};
use soyeht_protocol::handshake::PANE_BINDING_ENV;
use soyeht_ptyd::wire::GEMINI_SYSTEM_DEFAULTS_ENV;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

const CODEX: &str = "registry.codex-acp";
const GEMINI: &str = "registry.gemini";
const CURSOR: &str = "registry.cursor";
const OPENCODE: &str = "registry.opencode";
const ANTIGRAVITY: &str = "registry.antigravity-acp";

/// The folder of Soyeht's own files that a harness reads at its start: hook settings and plugins.
const HOOK_FILES: &str = "harness-hooks";
/// The folder of the logs of the harnesses that name their conversation in one.
pub(super) const LOG_FILES: &str = "harness-logs";
/// Whether the harnesses whose hook is one command line (they have no argument list to give) are
/// given it. The line is quoted for the shell each of them runs it through, which is proven on Unix
/// only: on Windows these panes start with no hook and are `unbound` until it is.
const LINE_HOOKS: bool = !cfg!(windows);
/// The most a hook of these harnesses may take, which is a `soyeht` call that answers at once.
const HOOK_TIMEOUT_MS: u64 = 5_000;
/// The package Gemini CLI is installed as; its manifest says the release.
const GEMINI_PACKAGE: &str = "@google/gemini-cli";
/// The first Gemini CLI release that reads a system-defaults file only when the file and every
/// folder above it are root's, and warns about any other (ADR 0194, "Gemini CLI from 0.60.0").
const GEMINI_ROOT_OWNED_DEFAULTS: Version = Version::new(0, 60, 0);
/// The most of a package manifest that is read.
const MANIFEST_BYTES: u64 = 64 * 1024;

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

/// The arguments and environment that make `harness`, installed as `program` (a canonical path),
/// tell its session, for the pane whose process is `instance_key`. A harness this does not know
/// has no way to be told, so no pane starts it.
pub(super) fn start(
    data_directory: &Path,
    harness: &str,
    program: &Path,
    instance_key: &str,
    hook_binding: &Binding,
    tools: &Tools,
) -> Result<Start> {
    match harness {
        CLAUDE_HARNESS_ID => claude(data_directory, hook_binding, tools),
        CODEX => codex(data_directory, tools),
        GEMINI => gemini(data_directory, program),
        CURSOR => cursor(data_directory),
        OPENCODE => Ok(opencode()),
        ANTIGRAVITY => antigravity(data_directory, instance_key),
        _ => Err(errors::harness_unavailable(
            "Harness has no session-scoped terminal hook integration",
        )),
    }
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

/// `--settings` carries the hooks, `--session-id` the id Soyeht chose, and `--mcp-config` the Soyeht
/// server, which is added to the person's own and inherits the pane's environment. `--mcp-config`
/// takes every word up to the next option, so it is never the last one. Where an administrator
/// manages the servers Claude Code refuses to start with the option, so the pane starts without the
/// server, as it does when the server is not installed.
fn claude(data_directory: &Path, hook_binding: &Binding, tools: &Tools) -> Result<Start> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut settings = terminal_hook_settings(data_directory, hook_binding)?;
    add_view_hooks(&mut settings, data_directory)?;
    let mut args = Vec::new();
    if let Some((server, server_args)) = &tools.server
        && !defaults_taken(&tools.claude_managed)
    {
        args = vec!["--mcp-config".into(), claude_servers(server, server_args)];
        settings["autoMode"] = auto_mode::setting();
    }
    let settings = serde_json::to_string(&settings)
        .map_err(|_| errors::internal("Terminal hook settings could not be encoded"))?;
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
fn claude_servers(command: &str, args: &[String]) -> String {
    let server = json!({"type":"stdio","command":command,"args":args});
    json!({"mcpServers":{SERVER_NAME:server}}).to_string()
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
/// the session's first prompt is sent.
fn codex(data_directory: &Path, tools: &Tools) -> Result<Start> {
    let mut args = match &tools.server {
        Some((server, server_args)) => {
            let overrides = codex_server(server, server_args, cfg!(windows));
            if overrides.is_none() {
                report_without_server(&WITHOUT_SERVER, "script_argument");
            }
            overrides.unwrap_or_default()
        }
        None => Vec::new(),
    };
    if LINE_HOOKS {
        let line = toml_string(&session_hook_line(data_directory, CODEX)?);
        args.extend(CODEX_HOOK_EVENTS.iter().flat_map(|event| {
            [
                "-c".to_owned(),
                format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={line}}}]}}]"),
            ]
        }));
    }
    Ok(Start {
        args,
        ..Start::default()
    })
}

/// The events of Gemini CLI's hooks that tell Soyeht the session and the state of its question
/// dialog.
const GEMINI_HOOK_EVENTS: [&str; 4] = ["SessionStart", "Notification", "AfterTool", "AfterAgent"];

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
    match installed_release(program, GEMINI_PACKAGE) {
        Some(release) if release < GEMINI_ROOT_OWNED_DEFAULTS => {}
        Some(_) => {
            let session_id = uuid::Uuid::new_v4().to_string();
            return Ok(Start {
                args: vec!["--session-id".into(), session_id.clone()],
                session_id,
                ..Start::default()
            });
        }
        None => {
            log::Line::new("engine.harness_release_unknown")
                .field("harness", GEMINI)
                .emit();
            return Ok(Start::default());
        }
    }
    if !LINE_HOOKS || gemini_defaults_taken() {
        return Ok(Start::default());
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
/// above it that names the package says. `None` for a program outside such a folder (a shim or a
/// script that starts it) or a manifest that does not say. It reads a few small files and runs
/// nothing.
fn installed_release(program: &Path, package: &str) -> Option<Version> {
    program
        .ancestors()
        .skip(1)
        .filter_map(|folder| manifest(&folder.join("package.json")))
        .find(|manifest| manifest["name"] == package)?["version"]
        .as_str()
        .and_then(Version::parse)
}

/// The JSON of the plain file at `path`, if there is one. Anything else there (a pipe would hold
/// the Core lock this runs under) is not read.
fn manifest(path: &Path) -> Option<Value> {
    if !path.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(MANIFEST_BYTES).read_to_end(&mut bytes));
    if let Err(error) = read {
        log::failure("engine.harness_manifest_unread", &error);
        return None;
    }
    // ignored: a manifest that is not JSON names no package, and the walk goes on
    serde_json::from_slice(&bytes).ok()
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

/// Writes `content` as JSON to `relative` under the harness hook files, unless it is already
/// there, and returns the path as text.
fn hook_file(data_directory: &Path, relative: &str, content: &Value) -> Result<String> {
    let path = data_directory.join(HOOK_FILES).join(relative);
    // Every folder from the hook files' own down is private, not only the last.
    let mut folder = data_directory.join(HOOK_FILES);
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
/// Codex may be installed as a script on Windows (`windows`), and the start of a script with a
/// double quote, a percent sign or a line break in an argument is refused. Folders that bring one
/// (`C:\Users\O'Brien`) leave the server out (`None`), so the pane starts as it did without it.
fn codex_server(command: &str, args: &[String], windows: bool) -> Option<Vec<String>> {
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
    (!windows || !overrides.iter().any(refused)).then_some(overrides)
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
pub(super) mod tests {
    use super::*;

    fn folder() -> crate::test_paths::Folder {
        crate::test_paths::scratch_folder("launch")
    }

    /// A program of the Gemini CLI package of `release`, installed as npm lays it out.
    fn gemini_program(directory: &Path, release: &str) -> PathBuf {
        let package = directory.join("lib/node_modules/@google/gemini-cli");
        std::fs::create_dir_all(package.join("bundle")).unwrap();
        let manifest = json!({"name":GEMINI_PACKAGE,"version":release});
        std::fs::write(package.join("package.json"), manifest.to_string()).unwrap();
        // A manifest nearer the program that is not the package's is walked over.
        std::fs::write(package.join("bundle/package.json"), r#"{"type":"module"}"#).unwrap();
        package.join("bundle/gemini.js")
    }

    fn started(harness: &str, directory: &Path) -> Start {
        started_as(harness, directory, &gemini_program(directory, "0.46.0"))
    }

    fn started_as(harness: &str, directory: &Path, program: &Path) -> Start {
        start(
            directory,
            harness,
            program,
            "instance-1",
            &Binding::generate().unwrap(),
            &tools(directory.join("no-managed-servers")),
        )
        .unwrap()
    }

    /// A machine with the Soyeht server installed, and `managed` as the administrator's file.
    pub(in crate::terminal_harness) fn tools(managed: PathBuf) -> Tools {
        let args = ["--data-dir".to_owned(), "/data".to_owned()];
        Tools {
            server: Some(("/opt/soyeht/soyeht-mcp".into(), args)),
            claude_managed: managed,
        }
    }

    /// The arguments of Codex that give it the Soyeht server: three keys, each after a `-c`.
    const CODEX_SERVER_WORDS: usize = 6;

    #[test]
    fn a_harness_whose_server_can_know_its_pane_is_given_the_soyeht_server_and_no_other_is() {
        let directory = folder();
        for (harness, given) in [
            (CLAUDE_HARNESS_ID, true),
            (CODEX, true),
            // Its servers belong to a background service, which may be another pane's.
            (OPENCODE, false),
            // No per-launch entry of these was seen to work.
            (CURSOR, false),
            (GEMINI, false),
            (ANTIGRAVITY, false),
        ] {
            let start = started(harness, &directory);
            let told = start.args.join(" ");
            assert_eq!(told.contains(SERVER_NAME), given, "{harness}");
            assert_eq!(told.contains("soyeht-mcp"), given, "{harness}");
            // The binding is in the environment of the process, never in what `ps` shows.
            assert!(!start.env.contains_key(PANE_BINDING_ENV), "{harness}");
        }
    }

    #[test]
    fn a_claude_that_cannot_have_the_server_starts_without_it_and_is_not_told_of_it() {
        let directory = folder();
        let managed = directory.join("managed-mcp.json");
        std::fs::write(&managed, "{}").unwrap();
        let mut missing = tools(directory.join("no-managed-servers"));
        missing.server = None;
        for tools in [&tools(managed), &missing] {
            let start = claude(&directory, &Binding::generate().unwrap(), tools).unwrap();
            assert_eq!(start.args[0], "--settings");
            assert_eq!(start.args[2], "--session-id");
            assert_eq!(start.args.len(), 4);
            let settings: Value = serde_json::from_str(&start.args[1]).unwrap();
            assert!(settings.get("autoMode").is_none() && settings["hooks"].is_object());
        }
        let codex = codex(&directory, &missing).unwrap();
        assert!(!codex.args.join(" ").contains(SERVER_NAME));
        assert!(claude_managed_servers().ends_with("managed-mcp.json"));
    }

    #[test]
    fn a_missing_server_is_left_out_and_logged_once() {
        // The unit tests run where no `soyeht-mcp` is installed.
        for harness in [CLAUDE_HARNESS_ID, OPENCODE] {
            assert!(Tools::of(&folder(), harness, None).server.is_none());
        }
        let streak = Mutex::new(Streak::once());
        assert!(report_without_server(&streak, "program:internal"));
        assert!(!report_without_server(&streak, "program:internal"));
    }

    #[test]
    fn the_server_entry_keeps_a_spaced_folder_name_whole_on_every_system() {
        for (command, data) in [
            ("/opt/So yeht/soyeht-mcp", "/home/a person/data"),
            (
                r"C:\Program Files\Soyeht\soyeht-mcp.exe",
                r"C:\Users\A Person\AppData\Local\soyeht",
            ),
        ] {
            let args = ["--data-dir".to_owned(), data.to_owned()];
            let servers: Value = serde_json::from_str(&claude_servers(command, &args)).unwrap();
            assert_eq!(
                servers,
                json!({"mcpServers":{"soyeht-workspace":
                    {"type":"stdio","command":command,"args":["--data-dir",data]}}})
            );
            // The rule of a Windows script refuses none of these.
            let codex = codex_server(command, &args, true).unwrap();
            assert_eq!(
                codex,
                [
                    "-c",
                    &format!("mcp_servers.soyeht-workspace.command='{command}'"),
                    "-c",
                    &format!("mcp_servers.soyeht-workspace.args=['--data-dir','{data}']"),
                    "-c",
                    "mcp_servers.soyeht-workspace.env_vars=['SOYEHT_PANE_BINDING']",
                ]
            );
            assert_eq!(codex.len(), CODEX_SERVER_WORDS);
        }
    }

    #[test]
    fn codex_on_windows_starts_without_the_server_when_a_script_could_not_be_given_its_folder() {
        let command = r"C:\Program Files\Soyeht\soyeht-mcp.exe";
        for data in [r"C:\Users\O'Brien\soyeht", r"C:\Users\100%\soyeht"] {
            let args = ["--data-dir".to_owned(), data.to_owned()];
            assert_eq!(codex_server(command, &args, true), None, "{data}");
            let elsewhere = codex_server(command, &args, false).unwrap();
            assert_eq!(elsewhere.len(), CODEX_SERVER_WORDS, "{data}");
        }
    }

    #[test]
    fn claude_is_given_the_hook_and_the_session_id_it_names_its_record_by() {
        let directory = folder();
        let start = started(CLAUDE_HARNESS_ID, &directory);
        // `--mcp-config` takes every word up to the next option, so another one follows it.
        assert_eq!(start.args[0], "--mcp-config");
        assert_eq!(start.args[2], "--settings");
        assert_eq!(start.args[4], "--session-id");
        assert_eq!(start.args[5], start.session_id);
        assert_eq!(start.args.len(), 6);
        let settings: Value = serde_json::from_str(&start.args[3]).unwrap();
        // Its auto mode is told what the server is, and no permission is granted.
        let told = &settings["autoMode"]["environment"];
        assert_eq!(told[0], "$defaults");
        assert!(told[1].as_str().unwrap().contains(SERVER_NAME));
        assert!(settings.get("permissions").is_none());
        assert_eq!(
            settings["hooks"]["SessionStart"][0]["hooks"][0]["args"][3],
            CLAUDE_HARNESS_ID
        );
        // The events of its question dialog tell the same command, beside the experiment's hook.
        for event in [
            "PermissionRequest",
            "PostToolUse",
            "Stop",
            "UserPromptSubmit",
        ] {
            let hooks = settings["hooks"][event][0]["hooks"].as_array().unwrap();
            assert_eq!(hooks.len(), 2, "{event}");
            assert_eq!(hooks[0]["args"][2], "__experiment-hook");
            assert_eq!(hooks[1]["args"][2], "__session-hook");
        }
        assert!(start.env.is_empty() && start.log.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn codex_gets_an_override_of_its_configuration_for_each_event_and_no_file() {
        let directory = folder();
        let start = started(CODEX, &directory);
        let hooks = &start.args[CODEX_SERVER_WORDS..];
        assert_eq!(hooks.len(), 2 * CODEX_HOOK_EVENTS.len());
        for (pair, event) in hooks.chunks(2).zip(CODEX_HOOK_EVENTS) {
            assert_eq!(pair[0], "-c");
            assert!(
                pair[1].starts_with(&format!(
                    "hooks.{event}=[{{hooks=[{{type=\"command\",command=\""
                )),
                "{}",
                pair[1]
            );
            assert!(pair[1].contains("__session-hook"));
        }
        assert!(start.session_id.is_empty());
        assert!(!directory.join(HOOK_FILES).exists());
    }

    #[test]
    fn a_machine_that_has_gemini_defaults_leaves_the_pane_untold() {
        let folder = folder();
        let defaults = folder.join("system-defaults.json");
        assert!(!defaults_taken(&defaults));
        std::fs::write(&defaults, "{}").unwrap();
        assert!(defaults_taken(&defaults));
        // The place is the program's own, never one an environment of the engine moves.
        assert!(default_defaults_file().ends_with("system-defaults.json"));
    }

    #[cfg(unix)]
    #[test]
    fn gemini_gets_a_defaults_file_by_the_environment_and_writes_it_once() {
        let directory = folder();
        let start = started(GEMINI, &directory);
        if gemini_defaults_taken() {
            // This machine has Gemini defaults of its own, which are not replaced.
            assert!(start.env.is_empty());
            return;
        }
        assert!(start.args.is_empty());
        let path = &start.env[GEMINI_SYSTEM_DEFAULTS_ENV];
        assert_eq!(
            Path::new(path),
            directory
                .join(HOOK_FILES)
                .join("gemini-system-defaults.json")
        );
        let written = std::fs::metadata(path).unwrap().modified().unwrap();
        let settings: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            settings["hooks"].as_object().unwrap().len(),
            GEMINI_HOOK_EVENTS.len()
        );
        for event in ["SessionStart", "Notification", "AfterTool", "AfterAgent"] {
            let hook = &settings["hooks"][event][0]["hooks"][0];
            assert_eq!(hook["type"], "command", "{event}");
            assert!(
                hook["command"]
                    .as_str()
                    .unwrap()
                    .ends_with(" 'registry.gemini'"),
                "{event}"
            );
        }
        // A second pane's launch finds the file as it is.
        started(GEMINI, &directory);
        assert_eq!(
            std::fs::metadata(path).unwrap().modified().unwrap(),
            written
        );
    }

    #[test]
    fn a_gemini_that_wants_root_owned_defaults_is_given_the_session_id_and_no_file() {
        let directory = folder();
        for release in [
            "0.60.0",
            "0.74.1",
            "0.76.0-nightly.20261218.gd2cc59adf",
            "1.0.0",
        ] {
            let start = started_as(GEMINI, &directory, &gemini_program(&directory, release));
            assert_eq!(
                start.args,
                ["--session-id", start.session_id.as_str()],
                "{release}"
            );
            assert!(soyeht_transcript::is_session_id(&start.session_id));
            assert!(start.env.is_empty() && start.log.is_empty(), "{release}");
        }
        assert!(!directory.join(HOOK_FILES).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_gemini_before_the_root_rule_keeps_its_hook_and_is_given_no_id() {
        let directory = folder();
        for release in ["0.46.0", "0.59.0"] {
            let start = started_as(GEMINI, &directory, &gemini_program(&directory, release));
            assert!(
                start.args.is_empty() && start.session_id.is_empty(),
                "{release}"
            );
            assert_eq!(
                start.env.contains_key(GEMINI_SYSTEM_DEFAULTS_ENV),
                !gemini_defaults_taken(),
                "{release}"
            );
        }
    }

    #[test]
    fn a_gemini_whose_release_cannot_be_told_is_given_nothing() {
        let directory = folder();
        let program = gemini_program(&directory, "soon");
        let manifest = program.parent().unwrap().with_file_name("package.json");
        for (program, written) in [
            (&directory.join("bin/gemini"), None),
            (&program, None),
            (&program, Some(r#"{"name":"another","version":"0.46.0"}"#)),
            (&program, Some("not json")),
        ] {
            if let Some(written) = written {
                std::fs::write(&manifest, written).unwrap();
            }
            let start = started_as(GEMINI, &directory, program);
            assert!(start.args.is_empty() && start.env.is_empty(), "{written:?}");
            assert!(start.session_id.is_empty());
        }
        assert!(!directory.join(HOOK_FILES).exists());
    }

    #[cfg(unix)]
    #[test]
    fn cursor_gets_a_plugin_folder_whose_hook_runs_at_the_start_of_a_chat() {
        let directory = folder();
        let start = started(CURSOR, &directory);
        assert_eq!(start.args[0], "--plugin-dir");
        let plugin = Path::new(&start.args[1]);
        assert!(plugin.join(".cursor-plugin/plugin.json").is_file());
        let hooks: Value =
            serde_json::from_slice(&std::fs::read(plugin.join("hooks/hooks.json")).unwrap())
                .unwrap();
        assert_eq!(hooks["version"], 1);
        assert!(
            hooks["hooks"]["sessionStart"][0]["command"]
                .as_str()
                .unwrap()
                .contains("__session-hook")
        );
    }

    #[test]
    fn opencode_is_given_an_id_it_accepts_and_the_engine_can_name_a_record_by() {
        let directory = folder();
        let first = started(OPENCODE, &directory);
        assert_eq!(first.args, ["--session", first.session_id.as_str()]);
        assert!(first.session_id.starts_with("ses_") && first.session_id.len() == 30);
        assert!(soyeht_transcript::is_session_id(&first.session_id));
        assert_ne!(first.session_id, started(OPENCODE, &directory).session_id);
    }

    #[test]
    fn antigravity_is_given_a_log_of_its_own_in_a_private_folder() {
        let directory = folder();
        let start = started(ANTIGRAVITY, &directory);
        assert_eq!(start.args, ["--log-file", start.log.as_str()]);
        assert_eq!(
            Path::new(&start.log),
            directory.join(LOG_FILES).join("instance-1.log")
        );
        assert!(directory.join(LOG_FILES).is_dir());
    }

    #[test]
    fn a_harness_with_no_way_to_be_told_is_not_started() {
        let error = start(
            Path::new("/unused"),
            "registry.other",
            Path::new("/unused/other"),
            "i",
            &Binding::generate().unwrap(),
            &tools("/unused".into()),
        )
        .err()
        .unwrap();
        assert!(matches!(error, crate::errors::Error::HarnessUnavailable(_)));
    }

    #[test]
    fn a_text_stays_one_toml_string_whatever_it_holds() {
        assert_eq!(toml_literal(r"C:\a b"), r"'C:\a b'");
        assert_eq!(toml_literal("it's"), "\"it's\"");
        assert_eq!(toml_literal("a\nb"), "\"a\\nb\"");
        assert_eq!(toml_string("a\\b\"c"), "\"a\\\\b\\\"c\"");
        // A control character would end a line of the configuration, or be refused by it.
        assert_eq!(
            toml_string("a\nb\tc\u{1b}d\u{7f}"),
            "\"a\\nb\\tc\\u001Bd\\u007F\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn every_folder_of_the_hook_files_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let directory = folder();
        started(CURSOR, &directory);
        for relative in [
            "harness-hooks",
            "harness-hooks/cursor-plugin",
            "harness-hooks/cursor-plugin/hooks",
        ] {
            let mode = std::fs::metadata(directory.join(relative))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{relative}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_harness_whose_hook_is_a_command_line_starts_without_one_on_windows() {
        let directory = folder();
        for harness in [CODEX, GEMINI, CURSOR] {
            let start = started(harness, &directory);
            assert!(!start.args.iter().any(|arg| arg.contains("hook")));
            assert!(start.env.is_empty());
        }
    }
}
