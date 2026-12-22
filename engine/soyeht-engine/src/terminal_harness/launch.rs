//! How each harness is started in a terminal pane so that it tells Soyeht which session it is
//! (contract 28, section 3; ADR 0194, "How each harness tells its session").
//!
//! Every way here is per launch, in the program's arguments or environment or in a file of
//! Soyeht's own folder: nothing edits a file of the person's. A harness that can be given the id
//! of its session is given one; one with a hook gets a `SessionStart` hook that runs
//! `soyeht __session-hook`; one with neither writes a log of its own that names its conversation.

use crate::{
    agents::{
        hooks::{CLAUDE_HARNESS_ID, add_view_hooks, session_hook_line, terminal_hook_settings},
        state::Binding,
    },
    errors::{self, Result},
};
use serde_json::{Value, json};
use soyeht_platform::fs::{WriteMode, ensure_private_dir, write_atomic};
use soyeht_ptyd::wire::GEMINI_SYSTEM_DEFAULTS_ENV;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const CODEX: &str = "registry.codex-acp";
pub(crate) const GEMINI: &str = "registry.gemini";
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

/// Whether a harness started this way is told to say its session, on a system where the hooks
/// of one command line are given (`line_hooks`) and where the machine has Gemini defaults of
/// its own or not (`defaults_taken`). Where it is not, the pane starts with no hook and is
/// `unbound`.
fn told(way: Way, line_hooks: bool, defaults_taken: impl FnOnce() -> bool) -> bool {
    match way {
        Way::Claude | Way::Opencode | Way::Antigravity => true,
        Way::Codex | Way::Cursor => line_hooks,
        Way::Gemini => line_hooks && !defaults_taken(),
    }
}

/// [`told`] on this system and this machine. It may read the disk.
fn told_here(way: Way) -> bool {
    told(way, LINE_HOOKS, gemini_defaults_taken)
}

/// Whether a pane started with `harness` starts bound here, whatever is installed.
pub(super) fn starts_bound(harness: &str) -> bool {
    way(harness).is_some_and(told_here)
}

/// The arguments and environment that make `harness` tell its session, for the pane whose process
/// is `instance_key`. A harness this does not know has no way to be told, so no pane starts it.
pub(super) fn start(
    data_directory: &Path,
    harness: &str,
    instance_key: &str,
    hook_binding: &Binding,
) -> Result<Start> {
    let Some(way) = way(harness) else {
        return Err(errors::harness_unavailable(
            "Harness has no session-scoped terminal hook integration",
        ));
    };
    if !told_here(way) {
        return Ok(Start::default());
    }
    match way {
        Way::Claude => claude(data_directory, hook_binding),
        Way::Codex => codex(data_directory),
        Way::Gemini => gemini(data_directory),
        Way::Cursor => cursor(data_directory),
        Way::Opencode => Ok(opencode()),
        Way::Antigravity => antigravity(data_directory, instance_key),
    }
}

/// `--settings` carries the hooks, and `--session-id` the id Soyeht chose.
fn claude(data_directory: &Path, hook_binding: &Binding) -> Result<Start> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut settings = terminal_hook_settings(data_directory, hook_binding)?;
    add_view_hooks(&mut settings, data_directory)?;
    let settings = serde_json::to_string(&settings)
        .map_err(|_| errors::internal("Terminal hook settings could not be encoded"))?;
    Ok(Start {
        args: vec![
            "--settings".into(),
            settings,
            "--session-id".into(),
            session_id.clone(),
        ],
        session_id,
        ..Start::default()
    })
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
fn codex(data_directory: &Path) -> Result<Start> {
    let line = toml_string(&session_hook_line(data_directory, CODEX)?);
    let args = CODEX_HOOK_EVENTS
        .iter()
        .flat_map(|event| {
            [
                "-c".to_owned(),
                format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={line}}}]}}]"),
            ]
        })
        .collect();
    Ok(Start {
        args,
        ..Start::default()
    })
}

/// Gemini CLI reads its lowest-precedence settings, "system defaults", from the file the
/// environment names, and the hooks of every scope are put together, so these are added to the
/// person's and an administrator's. The enforced system settings are another file and scope and
/// are not touched. The variable also moves the place Gemini looks for the system-defaults file, so
/// a machine that has one (or the variable) leaves the pane unbound rather than lose it.
fn gemini(data_directory: &Path) -> Result<Start> {
    let handler = json!({
        "type":"command",
        "command":session_hook_line(data_directory, GEMINI)?,
        "timeout":HOOK_TIMEOUT_MS
    });
    let settings = json!({"hooks":{"SessionStart":[{"hooks":[handler]}]}});
    let path = hook_file(data_directory, "gemini-system-defaults.json", &settings)?;
    Ok(Start {
        env: BTreeMap::from([(GEMINI_SYSTEM_DEFAULTS_ENV.to_owned(), path)]),
        ..Start::default()
    })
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
mod tests {
    use super::*;

    fn folder() -> crate::test_paths::Folder {
        crate::test_paths::scratch_folder("launch")
    }

    fn started(harness: &str, directory: &Path) -> Start {
        start(
            directory,
            harness,
            "instance-1",
            &Binding::generate().unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn claude_is_given_the_hook_and_the_session_id_it_names_its_record_by() {
        let directory = folder();
        let start = started(CLAUDE_HARNESS_ID, &directory);
        assert_eq!(start.args[0], "--settings");
        assert_eq!(start.args[2], "--session-id");
        assert_eq!(start.args[3], start.session_id);
        let settings: Value = serde_json::from_str(&start.args[1]).unwrap();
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
        assert_eq!(start.args.len(), 2 * CODEX_HOOK_EVENTS.len());
        for (pair, event) in start.args.chunks(2).zip(CODEX_HOOK_EVENTS) {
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
        let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(hook["type"], "command");
        assert!(
            hook["command"]
                .as_str()
                .unwrap()
                .ends_with(" 'registry.gemini'")
        );
        // A second pane's launch finds the file as it is.
        started(GEMINI, &directory);
        assert_eq!(
            std::fs::metadata(path).unwrap().modified().unwrap(),
            written
        );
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
            "i",
            &Binding::generate().unwrap(),
        )
        .err()
        .unwrap();
        assert!(matches!(error, crate::errors::Error::HarnessUnavailable(_)));
        assert!(!starts_bound("registry.other"));
        assert!(starts_bound(OPENCODE));
    }

    #[test]
    fn a_pane_starts_bound_only_where_its_harness_can_be_told() {
        let bound = |line_hooks, defaults| {
            WAYS.iter()
                .filter(|(_, way)| told(*way, line_hooks, || defaults))
                .map(|(id, _)| *id)
                .collect::<Vec<_>>()
        };
        assert_eq!(bound(true, false), WAYS.map(|(id, _)| id));
        // A machine with Gemini defaults of its own keeps them.
        assert_eq!(
            bound(true, true),
            [CLAUDE_HARNESS_ID, CODEX, CURSOR, OPENCODE, ANTIGRAVITY]
        );
        // Windows: the hooks of one command line are not given.
        assert_eq!(
            bound(false, false),
            [CLAUDE_HARNESS_ID, OPENCODE, ANTIGRAVITY]
        );
    }

    /// The pane's header and `agent.list` name a harness only when the scan of the foreground
    /// knows it: one that can be started and is not known there would run unnamed.
    #[test]
    fn every_harness_a_pane_can_start_is_known_by_the_foreground_scan() {
        for (harness, _) in WAYS {
            assert!(crate::terminal_foreground::knows(harness), "{harness}");
        }
    }

    #[test]
    fn a_text_stays_one_toml_string_whatever_it_holds() {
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
            assert!(start.args.is_empty() && start.env.is_empty());
        }
    }
}
