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
        user_cli::Version,
    },
    errors::{self, Result},
};
use serde_json::{Value, json};
use soyeht_platform::{
    fs::{WriteMode, ensure_private_dir, write_atomic},
    log,
};
use soyeht_ptyd::wire::GEMINI_SYSTEM_DEFAULTS_ENV;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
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
) -> Result<Start> {
    match harness {
        CLAUDE_HARNESS_ID => claude(data_directory, hook_binding),
        CODEX => codex(data_directory),
        GEMINI => gemini(data_directory, program),
        CURSOR => cursor(data_directory),
        OPENCODE => Ok(opencode()),
        ANTIGRAVITY => antigravity(data_directory, instance_key),
        _ => Err(errors::harness_unavailable(
            "Harness has no session-scoped terminal hook integration",
        )),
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
    if !LINE_HOOKS {
        return Ok(Start::default());
    }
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
        )
        .err()
        .unwrap();
        assert!(matches!(error, crate::errors::Error::HarnessUnavailable(_)));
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
