use soyeht_protocol::HarnessEnvironmentVariable;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

mod cache;
#[cfg(unix)]
mod probe;

static LAUNCH_PATH: cache::Cache = cache::Cache::new();

/// The system's program folders, for when nothing else names one.
#[cfg(unix)]
const SYSTEM_FOLDERS: &str = "/usr/bin:/bin";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchPath {
    pub value: String,
    pub issue: Option<LaunchPathIssue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchPathIssue {
    MissingShell,
    UnsupportedShell,
    UnavailableShell,
    ProbeFailed,
    ProbeTimedOut,
    OutputTooLarge,
    InvalidOutput,
}

impl soyeht_platform::log::Failure for LaunchPathIssue {
    fn failure_kind(&self) -> String {
        match self {
            Self::MissingShell => "missing_shell",
            Self::UnsupportedShell => "unsupported_shell",
            Self::UnavailableShell => "unavailable_shell",
            Self::ProbeFailed => "probe_failed",
            Self::ProbeTimedOut => "probe_timed_out",
            Self::OutputTooLarge => "output_too_large",
            Self::InvalidOutput => "invalid_output",
        }
        .into()
    }
}

/// An interactive login shell knows the `PATH` the person's terminals have; the engine, which
/// the desktop may have started without it, asks that shell and falls back to its own.
#[cfg(unix)]
fn resolve_launch_path() -> LaunchPath {
    match probe::login_shell_path() {
        Ok(value) => LaunchPath { value, issue: None },
        Err(issue) => LaunchPath {
            value: std::env::var("PATH").unwrap_or_else(|_| SYSTEM_FOLDERS.into()),
            issue: Some(issue),
        },
    }
}

/// Windows builds the account's environment anew from the registry, so a program installed after
/// the engine started is found on rescan without restarting the engine.
#[cfg(windows)]
fn resolve_launch_path() -> LaunchPath {
    let from_block = match soyeht_platform::user::environment() {
        Ok(entries) => path_from_entries(&entries),
        // ignored: falls back to the engine's own PATH when the account block cannot be read
        Err(_) => None,
    };
    LaunchPath {
        value: from_block.unwrap_or_else(|| std::env::var("PATH").unwrap_or_default()),
        issue: None,
    }
}

#[cfg(windows)]
fn path_from_entries(entries: &[(OsString, OsString)]) -> Option<String> {
    entries
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
        .and_then(|(_, value)| value.to_str())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Starts the engine with the `PATH` remembered in `directory` and asks the shell again in the
/// background, so a restart does not wait for the shell.
pub fn warm_launch_path(directory: &Path) {
    LAUNCH_PATH.warm(directory, resolve_launch_path);
}

pub fn launch_path_resolution() -> LaunchPath {
    LAUNCH_PATH.resolution(resolve_launch_path)
}

pub fn launch_path() -> String {
    launch_path_resolution().value
}

/// Asks the shell again, for a rescan. Waits for the shell, so it never runs under the Core
/// lock; every other reader keeps the previous answer meanwhile.
pub fn refresh_launch_path() -> LaunchPath {
    LAUNCH_PATH.refresh(resolve_launch_path)
}

/// The launch `PATH` as the search path of a program the engine starts itself (`wt`, `git`,
/// `lsof`). Those looked at the engine's own process `PATH`, which for an engine started at login
/// is the user manager's and lacks the folders a login shell adds (`~/.local/bin`, `~/.cargo/bin`).
/// Only the absolute entries stay: an empty or relative one names the folder the program runs
/// in, which may be a repository someone else wrote. What the person starts gets the `PATH` as
/// it is ([`launch_environment`]).
/// Waits for the shell when no answer is known yet, so it never runs under the Core lock.
pub fn launch_search_path() -> OsString {
    absolute_entries(launch_path().as_ref())
}

/// The entries of `path` that are absolute, in their order, and the system's program folder when
/// there is none: a program takes an empty `PATH` for the folder it runs in.
fn absolute_entries(path: &OsStr) -> OsString {
    let absolute: Vec<_> = std::env::split_paths(path)
        .filter(|entry| entry.is_absolute())
        .collect();
    match std::env::join_paths(&absolute) {
        Ok(joined) if !absolute.is_empty() => joined,
        // No entry is left, or one holds a character no `PATH` can: entries split from a `PATH`
        // cannot, so there is no failure here to report.
        _ => system_folders(),
    }
}

#[cfg(unix)]
fn system_folders() -> OsString {
    SYSTEM_FOLDERS.into()
}

#[cfg(windows)]
fn system_folders() -> OsString {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&windows).join("System32").into()
}

/// The environment of a git command the engine runs on the person's behalf: git, and every program
/// git itself starts (a filter driver, a credential helper), are looked up on the launch `PATH`,
/// so they are found where the person's shell finds them (ADR 0135). On Windows, and where no
/// login shell answers, the launch `PATH` is the engine's own.
/// Waits for the shell when no answer is known yet, so it never runs under the Core lock.
pub fn git_probe() -> soyeht_platform::git::Probe {
    git_probe_on(&launch_search_path())
}

/// [`git_probe`] with `path` as the launch `PATH`.
pub fn git_probe_on(path: &OsStr) -> soyeht_platform::git::Probe {
    soyeht_platform::git::Probe {
        path: path.to_owned(),
        ..soyeht_platform::git::Probe::system()
    }
}

pub fn launch_environment() -> BTreeMap<String, String> {
    BTreeMap::from([("PATH".into(), launch_path())])
}

pub fn launch_environment_with(
    recipe: Option<&[HarnessEnvironmentVariable]>,
) -> BTreeMap<String, String> {
    let mut environment = launch_environment();
    for variable in recipe.into_iter().flatten() {
        // Without case: Windows takes `Path` for `PATH`.
        let name = variable.key.to_ascii_uppercase();
        if !matches!(name.as_str(), "PATH" | "HOME" | "USER" | "LOGNAME")
            && !name.starts_with("SOYEHT_")
        {
            environment.insert(variable.key.clone(), variable.value.clone());
        }
    }
    environment
}

pub fn candidate_directories(recipe_directories: &[PathBuf]) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let mut seen = BTreeSet::new();
    for directory in std::env::split_paths(&launch_path()) {
        if seen.insert(directory.clone()) {
            directories.push(directory);
        }
    }
    for directory in recipe_directories {
        if seen.insert(directory.clone()) {
            directories.push(directory.clone());
        }
    }
    directories
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_path_of_the_engines_programs_keeps_only_absolute_entries() {
        let (absolute, relative): (&[&str], &[&str]) = if cfg!(windows) {
            (
                &[r"C:\Program Files\Git\cmd", r"\\server\share\bin"],
                &["", ".", r".\bin", "bin", r"~\bin", "C:bin", r"\bin"],
            )
        } else {
            (
                &["/opt/a folder/bin", "/usr/bin"],
                &["", ".", "./bin", "bin", "~/bin"],
            )
        };
        for entry in relative {
            let mixed = std::env::join_paths([entry, absolute[0], entry, absolute[1], entry]);
            assert_eq!(
                absolute_entries(&mixed.unwrap()),
                std::env::join_paths(absolute).unwrap(),
                "{entry:?}"
            );
        }
        let nothing = absolute_entries(&std::env::join_paths(relative).unwrap());
        assert_eq!(nothing, system_folders());
        assert!(std::env::split_paths(&nothing).all(|entry| entry.is_absolute()));
    }

    #[test]
    fn launch_environment_carries_the_resolved_path_to_the_child() {
        let environment = launch_environment();
        assert_eq!(environment.get("PATH"), Some(&launch_path()));
        assert!(!environment.contains_key("HOME"));
    }

    #[test]
    fn recipe_environment_extends_but_cannot_replace_user_identity() {
        let environment = launch_environment_with(Some(&[
            HarnessEnvironmentVariable {
                key: "AGENT_MODE".into(),
                value: "acp".into(),
            },
            HarnessEnvironmentVariable {
                key: "HOME".into(),
                value: "/tmp/empty".into(),
            },
            HarnessEnvironmentVariable {
                key: "Path".into(),
                value: "/tmp/empty".into(),
            },
        ]));
        assert_eq!(environment.get("AGENT_MODE"), Some(&"acp".into()));
        assert_eq!(environment.get("PATH"), Some(&launch_path()));
        assert!(!environment.contains_key("HOME") && !environment.contains_key("Path"));
    }

    #[test]
    fn recipe_directories_follow_the_shared_fallbacks() {
        let recipe = PathBuf::from("/tmp/recipe-bin");
        let directories = candidate_directories(std::slice::from_ref(&recipe));
        assert_eq!(directories.last(), Some(&recipe));
        let inherited: Vec<_> = std::env::split_paths(&launch_path()).collect();
        assert!(
            directories
                .iter()
                .all(|path| path == &recipe || inherited.contains(path)),
            "no fallback directory is invented beyond the launch path and the recipe"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_launch_path_reads_path_ignoring_case_and_skips_empty() {
        let entries = vec![
            (OsString::from("TEMP"), OsString::from(r"C:\Temp")),
            (
                OsString::from("Path"),
                OsString::from(r"C:\Tools;C:\Windows"),
            ),
        ];
        assert_eq!(
            path_from_entries(&entries).as_deref(),
            Some(r"C:\Tools;C:\Windows")
        );
        assert_eq!(
            path_from_entries(&[(OsString::from("PATH"), OsString::new())]),
            None
        );
    }
}
