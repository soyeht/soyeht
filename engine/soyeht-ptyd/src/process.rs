use crate::wire::GEMINI_SYSTEM_DEFAULTS_ENV;
use crate::{
    Error, Result,
    child::Child,
    io::Output,
    pipe_guard::{self, Guard},
    pty::{self, MAX_DIMENSION, Resizer},
    session::Session,
    wire::{ProcessKind, Spawn},
};
use soyeht_protocol::handshake::PANE_BINDING_ENV;
use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::process::Command;

pub struct Spawned {
    pub child: Child,
    pub input: File,
    pub output: Output,
    pub pid: u32,
    /// Present for a terminal, which can be resized.
    pub resizer: Option<Resizer>,
    /// Present for a pipe process, which has a guardian (Unix) or a job (Windows).
    pub guard: Option<Guard>,
}

/// Starts the process `config` asks for. A terminal is given the variables of `session` too.
pub(crate) fn spawn(
    config: &Spawn,
    directory: &Path,
    instance_id: &str,
    session: &Session,
) -> Result<Spawned> {
    if config.argv.is_empty()
        || config.cols == 0
        || config.rows == 0
        || config.cols > MAX_DIMENSION
        || config.rows > MAX_DIMENSION
    {
        return Err(Error::InvalidSpawnParameters);
    }
    if matches!(config.kind, ProcessKind::PipesAcp | ProcessKind::PipesLsp) {
        return pipe_guard::spawn(config, directory, instance_id);
    }
    let mut command = command(config)?;
    // A variable the person chose for this program wins over the session's of that name.
    let session = session.variables();
    command.envs(session.filter(|(name, _)| !config.env.contains_key(*name)));
    let terminal = pty::spawn(command, config.rows, config.cols)?;
    Ok(Spawned {
        pid: terminal.child.id(),
        child: terminal.child,
        input: terminal.input,
        output: terminal.output,
        resizer: Some(terminal.resizer),
        guard: None,
    })
}

/// The names a child inherits from the supervisor. Shells need these; no engine credentials.
#[cfg(unix)]
fn inherited() -> impl Iterator<Item = &'static str> {
    [
        "HOME", "USER", "LOGNAME", "PATH", "LANG", "LC_ALL", "TMPDIR", "SHELL", "ZDOTDIR",
    ]
    .into_iter()
    .chain(USER_FOLDERS.iter().copied())
}

/// Where the person keeps their settings and data when it is not the default place under `HOME`
/// (the XDG base directories): a program that is not told looks at an empty folder.
#[cfg(all(unix, not(target_os = "macos")))]
const USER_FOLDERS: &[&str] = &[
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];
#[cfg(target_os = "macos")]
const USER_FOLDERS: &[&str] = &[];

/// The variables a Windows program needs to start at all: where the system and the user's
/// folders are.
#[cfg(windows)]
pub const SYSTEM_ENVIRONMENT: &[&str] = &[
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "PATHEXT",
    "TEMP",
    "TMP",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "OS",
];

#[cfg(windows)]
fn inherited() -> impl Iterator<Item = &'static str> {
    SYSTEM_ENVIRONMENT
        .iter()
        .copied()
        .chain(["PATH", "LANG", "LC_ALL"])
}

/// The variable that names the Claude Code executable the Claude adapter drives. An adapter
/// process may be given it (ADR 0137); a terminal has no use for it.
pub const CLAUDE_CODE_EXECUTABLE: &str = "CLAUDE_CODE_EXECUTABLE";

/// The one variable, with the one value, the engine gives the Codex adapter: it turns off the
/// request for a suggested next message that the adapter would send to the model, at high effort,
/// after every turn. The supervisor admits this exact pair for an adapter process and no other
/// value of the name, so the engine cannot pass an arbitrary environment through it.
pub const CODEX_PROMPT_SUGGESTIONS_OFF: (&str, &str) = ("CODEX_ACP_PROMPT_SUGGESTIONS", "false");

/// Whether `name` is a valid ASCII environment variable name (not starting with a digit).
fn valid_variable_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first == b'_' || first.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}

/// Names the supervisor reserves (compared without case) so user or harness variables cannot
/// replace identity or the supervisor's own special-meaning variables.
fn is_reserved_variable(name: &str) -> bool {
    name.as_bytes()
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"SOYEHT_"))
        || [
            "HOME",
            "USER",
            "LOGNAME",
            CLAUDE_CODE_EXECUTABLE,
            CODEX_PROMPT_SUGGESTIONS_OFF.0,
            PANE_BINDING_ENV,
            GEMINI_SYSTEM_DEFAULTS_ENV,
        ]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

/// Whether the engine may set `name` to `value` for a process of `kind`. A terminal is given its
/// binding (ADR 0165) and Gemini's defaults file; an adapter the program to drive (ADR 0137) and
/// the fixed pair above; both, what the person or a sign-in method chose. The names are kept
/// apart so that none is replaced by mistake: it is no security boundary, as the engine chooses
/// the program and its arguments too.
fn engine_may_set(name: &str, value: &str, kind: &ProcessKind) -> bool {
    matches!(
        name,
        "PATH" | "LANG" | "LC_ALL" | "TERM" | "COLORTERM" | "SHELL" | "PS1"
    ) || (name == CLAUDE_CODE_EXECUTABLE && *kind == ProcessKind::PipesAcp)
        || ((name, value) == CODEX_PROMPT_SUGGESTIONS_OFF && *kind == ProcessKind::PipesAcp)
        || (name == PANE_BINDING_ENV && *kind == ProcessKind::Pty)
        || (name == GEMINI_SYSTEM_DEFAULTS_ENV && *kind == ProcessKind::Pty)
        || (matches!(kind, ProcessKind::PipesAcp | ProcessKind::Pty)
            && valid_variable_name(name)
            && !is_reserved_variable(name))
}

/// What a child inherits from the process that starts it: the listed names that are set, with their
/// values. A terminal is given more (`session::terminal_environment`).
pub(crate) fn inherited_environment() -> impl Iterator<Item = (&'static str, OsString)> {
    inherited().filter_map(|name| Some((name, std::env::var_os(name)?)))
}

#[cfg(windows)]
type EnvEntry = (OsString, OsString);

/// Merges the account's Windows environment block with the supervisor's inherited names:
/// `SOYEHT_*` names (any case) are dropped, names compare without case, and inherited names go on
/// top except `PATH` when the block provides one.
#[cfg(windows)]
fn merge_terminal_env(block: Vec<EnvEntry>, base: &[(&str, OsString)]) -> Vec<EnvEntry> {
    let mut entries = std::collections::BTreeMap::new();
    for (name, value) in block {
        let key = name.to_string_lossy().to_uppercase();
        if key.starts_with("SOYEHT_") {
            continue;
        }
        // One spelling, so that a map of the names holds one.
        let name = if key == "PATH" { "PATH".into() } else { name };
        entries.insert(key, (name, value));
    }
    let block_has_path = entries
        .get("PATH")
        .is_some_and(|(_, value)| !value.is_empty());
    for (name, value) in base {
        let key = name.to_uppercase();
        if key == "PATH" && block_has_path {
            continue;
        }
        entries.insert(key, (OsString::from(name), value.clone()));
    }
    entries.into_values().collect()
}

/// The base environment of a terminal before `TERM`, session variables and `config.env`.
pub(crate) fn terminal_base_environment() -> Vec<(OsString, OsString)> {
    #[cfg(windows)]
    {
        let inherited: Vec<_> = inherited_environment().collect();
        match soyeht_platform::user::environment() {
            Ok(block) => merge_terminal_env(block, &inherited),
            Err(error) => {
                soyeht_platform::log::failure("ptyd.user_environment_failed", &error);
                inherited
                    .into_iter()
                    .map(|(name, value)| (OsString::from(name), value))
                    .collect()
            }
        }
    }
    #[cfg(not(windows))]
    {
        inherited_environment()
            .map(|(name, value)| (OsString::from(name), value))
            .collect()
    }
}

pub fn command(config: &Spawn) -> Result<Command> {
    for (name, value) in &config.env {
        if !engine_may_set(name, value, &config.kind) {
            return Err(Error::EnvironmentVariableNotAllowed);
        }
    }
    let mut command = Command::new(&config.argv[0]);
    command
        .args(&config.argv[1..])
        .current_dir(&config.cwd)
        .env_clear();
    if config.kind == ProcessKind::Pty {
        command.envs(terminal_base_environment());
    } else {
        command.envs(inherited_environment());
    }
    command.env("TERM", "xterm-256color");
    for (name, value) in &config.env {
        command.env(name, value);
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_of(kind: ProcessKind, name: &str) -> Spawn {
        Spawn {
            instance_key: "key".into(),
            generation: 1,
            kind,
            cwd: "/".into(),
            argv: vec!["/bin/true".into()],
            env: [(name.to_owned(), "/home/person/bin/claude".to_owned())].into(),
            cols: 80,
            rows: 24,
        }
    }

    #[test]
    fn only_an_adapter_may_be_told_which_claude_code_to_drive() {
        let claude = |kind| command(&spawn_of(kind, CLAUDE_CODE_EXECUTABLE)).map(|_| ());
        assert!(claude(ProcessKind::PipesAcp).is_ok());
        for kind in [ProcessKind::Pty, ProcessKind::PipesLsp] {
            assert!(matches!(
                claude(kind),
                Err(Error::EnvironmentVariableNotAllowed)
            ));
        }
    }

    #[test]
    fn only_an_adapter_is_given_the_fixed_pair_and_only_with_its_value() {
        let (name, value) = CODEX_PROMPT_SUGGESTIONS_OFF;
        let given = |kind, value: &str| {
            let mut config = spawn_of(kind, name);
            config.env.insert(name.into(), value.into());
            command(&config).map(|_| ())
        };
        assert!(given(ProcessKind::PipesAcp, value).is_ok());
        for refused in [
            given(ProcessKind::PipesAcp, "true"),
            given(ProcessKind::PipesAcp, ""),
            given(ProcessKind::PipesAcp, "false "),
            given(ProcessKind::Pty, value),
            given(ProcessKind::PipesLsp, value),
        ] {
            assert!(matches!(refused, Err(Error::EnvironmentVariableNotAllowed)));
        }
    }

    #[test]
    fn only_a_terminal_is_given_a_pane_binding() {
        let binding = |kind| command(&spawn_of(kind, PANE_BINDING_ENV)).map(|_| ());
        assert!(binding(ProcessKind::Pty).is_ok());
        for kind in [ProcessKind::PipesAcp, ProcessKind::PipesLsp] {
            assert!(matches!(
                binding(kind),
                Err(Error::EnvironmentVariableNotAllowed)
            ));
        }
    }

    #[test]
    fn only_a_terminal_is_given_geminis_system_defaults_file() {
        let settings = |kind| command(&spawn_of(kind, GEMINI_SYSTEM_DEFAULTS_ENV)).map(|_| ());
        assert!(settings(ProcessKind::Pty).is_ok());
        for kind in [ProcessKind::PipesAcp, ProcessKind::PipesLsp] {
            assert!(matches!(
                settings(kind),
                Err(Error::EnvironmentVariableNotAllowed)
            ));
        }
    }

    #[test]
    fn no_other_variable_is_taken_from_the_engine() {
        for name in [
            "CLAUDE_CODE_EXECUTABLE_2",
            "CODEX_PATH",
            "HOME",
            "LD_PRELOAD",
        ] {
            assert!(matches!(
                command(&spawn_of(ProcessKind::PipesLsp, name)),
                Err(Error::EnvironmentVariableNotAllowed)
            ));
        }
        assert!(command(&spawn_of(ProcessKind::Pty, "LANG")).is_ok());
    }

    #[test]
    fn adapter_and_terminal_admit_chosen_variables_and_refuse_reserved_or_invalid_names() {
        for kind in [ProcessKind::PipesAcp, ProcessKind::Pty] {
            for allowed in ["API_BASE_URL", "_PRIVATE_1", "customVar"] {
                assert!(
                    command(&spawn_of(kind.clone(), allowed)).is_ok(),
                    "{allowed}"
                );
            }
            for refused in [
                "",
                "1BAD",
                "BAD-NAME",
                "BAD=NAME",
                "HOME",
                "home",
                "User",
                "logname",
                "SOYEHT_TOKEN",
                "soyeht_profile",
                "claude_code_executable",
                "codex_acp_prompt_suggestions",
                "gemini_cli_system_defaults_path",
            ] {
                assert!(
                    matches!(
                        command(&spawn_of(kind.clone(), refused)),
                        Err(Error::EnvironmentVariableNotAllowed)
                    ),
                    "{refused}"
                );
            }
        }
        assert!(matches!(
            command(&spawn_of(ProcessKind::PipesLsp, "API_BASE_URL")),
            Err(Error::EnvironmentVariableNotAllowed)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_terminal_merges_account_block_without_soyeht_and_keeps_block_path() {
        let block = vec![
            (
                OsString::from("HTTP_PROXY"),
                OsString::from("http://p:8080"),
            ),
            (
                OsString::from("Path"),
                OsString::from(r"C:\fresh;C:\Windows"),
            ),
            (OsString::from("Temp"), OsString::from(r"C:\block-tmp")),
            (OsString::from("SOYEHT_PROFILE"), OsString::from("prod")),
            (OsString::from("soyeht_pane_binding"), OsString::from("tok")),
        ];
        let base = [
            ("PATH", OsString::from(r"C:\stale")),
            ("TEMP", OsString::from(r"C:\sup-tmp")),
        ];
        let merged = merge_terminal_env(block, &base);
        let find = |target: &str| {
            merged
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(target))
                .map(|(_, v)| v.as_os_str())
        };
        assert_eq!(
            find("HTTP_PROXY"),
            Some(std::ffi::OsStr::new("http://p:8080"))
        );
        assert_eq!(
            find("PATH"),
            Some(std::ffi::OsStr::new(r"C:\fresh;C:\Windows"))
        );
        assert_eq!(find("TEMP"), Some(std::ffi::OsStr::new(r"C:\sup-tmp")));
        assert_eq!(find("SOYEHT_PROFILE"), None);
        assert_eq!(find("SOYEHT_PANE_BINDING"), None);
        // Without PATH in the block, the supervisor's PATH stands.
        let fallback = merge_terminal_env(Vec::new(), &base);
        assert!(
            fallback
                .iter()
                .any(|(k, v)| k == "PATH" && v == std::ffi::OsStr::new(r"C:\stale"))
        );
    }
}
