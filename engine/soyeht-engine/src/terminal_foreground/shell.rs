//! The shell behind a terminal pane, and whether it keeps a bracketed paste on its line
//! (contract 29, H10).
//!
//! Only `zsh` 5.9+ (major 5) and `bash` 5.3+ (major 5) are verified. A shell's version is asked
//! once per executable path off the Core lock by running `<shell> --version`. Any other shell,
//! or one whose version cannot be read, is unverified.

use super::harnesses::command_name;
use crate::core::Core;
use soyeht_platform::log;
use soyeht_process::Limits;
use std::{
    collections::{BTreeMap, BTreeSet},
    process::Command,
    time::Duration,
};

/// How long a shell may take to say its version, and how much of what it says is read.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const VERSION_OUTPUT_BYTES: usize = 1024;

/// The shell process Soyeht started for a terminal pane.
struct PaneShell {
    instance_id: String,
    path: String,
    name: String,
}

/// What the engine knows of each terminal pane's shell and the probed versions by executable path.
#[derive(Default)]
pub(super) struct Shells {
    panes: BTreeMap<String, PaneShell>,
    versions: BTreeMap<String, Option<(u32, u32)>>,
}

/// Candidate shells across all live plain terminals whose version has not been asked yet.
pub(super) fn unprobed_live(core: &Core) -> Vec<(String, String)> {
    let panes = core
        .panes
        .iter()
        .filter(|(id, running)| core.live_terminal(id, &running.stored).is_some())
        .map(|(id, _)| id.as_str());
    core.foreground().shells.unprobed_for(panes)
}

/// Whether the version of every shell that may keep a paste on its line was asked.
pub(super) fn all_asked(core: &Core) -> bool {
    unprobed_live(core).is_empty()
}

impl Shells {
    /// Records the shell Soyeht started for `pane_id` (`argv[0]` of its `Spawn`).
    pub(super) fn note(&mut self, pane_id: &str, instance_id: &str, argv0: Option<&str>) {
        let Some(path) = argv0.filter(|path| !path.is_empty()) else {
            self.panes.remove(pane_id);
            return;
        };
        // A shell that did not say its version is asked again when a pane starts it anew.
        if self.versions.get(path) == Some(&None) {
            self.versions.remove(path);
        }
        let raw_name = command_name(path);
        let name = raw_name.strip_prefix('-').unwrap_or(&raw_name).to_owned();
        self.panes.insert(
            pane_id.to_owned(),
            PaneShell {
                instance_id: instance_id.to_owned(),
                path: path.to_owned(),
                name,
            },
        );
    }

    pub(super) fn forget(&mut self, pane_id: &str) {
        self.panes.remove(pane_id);
    }

    /// Candidate shells (`zsh` or `bash`) among `pane_ids` whose executable path has not been
    /// probed yet.
    pub(super) fn unprobed_for<'a>(
        &self,
        pane_ids: impl Iterator<Item = &'a str>,
    ) -> Vec<(String, String)> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for pane_id in pane_ids {
            let Some(shell) = self.panes.get(pane_id) else {
                continue;
            };
            if is_candidate(&shell.name)
                && !self.versions.contains_key(&shell.path)
                && seen.insert(shell.path.clone())
            {
                out.push((shell.path.clone(), shell.name.clone()));
            }
        }
        out
    }

    /// Stores the versions probed off the Core lock.
    pub(super) fn record_probed(&mut self, probed: Vec<(String, Option<(u32, u32)>)>) {
        for (path, version) in probed {
            self.versions.insert(path, version);
        }
    }

    pub(super) fn path_of(&self, pane_id: &str) -> Option<&str> {
        self.panes.get(pane_id).map(|shell| shell.path.as_str())
    }

    /// Whether `pane_id` runs a shell listed in H10 with a verified version.
    pub(super) fn is_verified(&self, pane_id: &str, instance_id: &str) -> bool {
        let Some(shell) = self
            .panes
            .get(pane_id)
            .filter(|shell| shell.instance_id == instance_id)
        else {
            return false;
        };
        self.versions
            .get(&shell.path)
            .and_then(|version| *version)
            .is_some_and(|version| is_safe_shell(&shell.name, version))
    }

    #[cfg(test)]
    pub(super) fn set_for_test(
        &mut self,
        pane_id: &str,
        instance_id: &str,
        path: &str,
        version: Option<(u32, u32)>,
    ) {
        self.note(pane_id, instance_id, Some(path));
        self.versions.insert(path.to_owned(), version);
    }
}

fn is_candidate(name: &str) -> bool {
    matches!(name, "zsh" | "bash")
}

/// Whether `name` at `version` is in the H10 list (`zsh` 5.9+, `bash` 5.3+, same major version).
pub(super) fn is_safe_shell(name: &str, version: (u32, u32)) -> bool {
    match name {
        "zsh" => version.0 == 5 && version.1 >= 9,
        "bash" => version.0 == 5 && version.1 >= 3,
        _ => false,
    }
}

/// Asks each `(path, name)` its version. Off the Core lock only: `soyeht_process::run` refuses
/// otherwise. A shell that did not answer has no version, so it is not run again at each read.
pub(super) fn probe(shells: &[(String, String)]) -> Vec<(String, Option<(u32, u32)>)> {
    shells
        .iter()
        .map(|(path, name)| {
            let mut command = Command::new(path);
            command.arg("--version");
            match soyeht_process::run(command, Limits::new(VERSION_TIMEOUT, VERSION_OUTPUT_BYTES)) {
                Ok(output) => {
                    let text = String::from_utf8_lossy(&output.stdout);
                    let version = output.success().then(|| parse_shell_version(name, &text));
                    (path.clone(), version.flatten())
                }
                Err(error) => {
                    log::failure("engine.shell_version_failed", &error);
                    (path.clone(), None)
                }
            }
        })
        .collect()
}

/// Parses `(major, minor)` from the first line of `zsh --version` or `bash --version`.
pub(super) fn parse_shell_version(name: &str, output: &str) -> Option<(u32, u32)> {
    let line = output.lines().next()?;
    let token = match name {
        "zsh" => line.strip_prefix("zsh ")?.split_whitespace().next()?,
        "bash" => {
            let after = line.split_once("version ")?.1;
            after.split(['(', ' ']).next()?
        }
        _ => return None,
    };
    let mut parts = token.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor_str: String = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let minor = minor_str.parse::<u32>().ok()?;
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_verifies_h10_shells() {
        let zsh_59 = parse_shell_version("zsh", "zsh 5.9 (arm64-apple-darwin25.0)\n").unwrap();
        assert_eq!(zsh_59, (5, 9));
        assert!(is_safe_shell("zsh", zsh_59));
        assert!(is_safe_shell("zsh", (5, 10)));
        assert!(!is_safe_shell("zsh", (5, 8)));
        assert!(!is_safe_shell("zsh", (6, 0)));

        let bash_53 =
            parse_shell_version("bash", "GNU bash, version 5.3.0(1)-release (x86_64)\n").unwrap();
        assert_eq!(bash_53, (5, 3));
        assert!(is_safe_shell("bash", bash_53));
        assert!(is_safe_shell("bash", (5, 4)));

        let bash_32 =
            parse_shell_version("bash", "GNU bash, version 3.2.57(1)-release (arm64)\n").unwrap();
        assert_eq!(bash_32, (3, 2));
        assert!(!is_safe_shell("bash", bash_32));
        assert!(!is_safe_shell("bash", (5, 0)));

        assert_eq!(parse_shell_version("dash", "dash 0.5.13"), None);
        assert!(!is_safe_shell("dash", (5, 9)));
    }

    #[test]
    fn a_shell_that_does_not_answer_is_asked_again_only_for_a_new_pane() {
        let mut shells = Shells::default();
        shells.note("one", "i-1", Some("/nowhere/zsh"));
        let asked = shells.unprobed_for(["one"].into_iter());
        assert_eq!(asked.len(), 1);
        shells.record_probed(probe(&asked));
        assert!(!shells.is_verified("one", "i-1"));
        assert!(shells.unprobed_for(["one"].into_iter()).is_empty());

        shells.note("two", "i-2", Some("/nowhere/zsh"));
        assert_eq!(shells.unprobed_for(["one", "two"].into_iter()).len(), 1);
    }
}
