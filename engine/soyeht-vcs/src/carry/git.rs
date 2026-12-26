//! One hardened way to run git on a repository: the person's configuration names programs
//! (hooks, filters, the file monitor, a signing program), and none of them may start.

use super::{Error, Result, Rules};
use crate::{GitEnvironment, port::process_error};
use soyeht_platform::git::Probe;
use soyeht_process::{Limits, Output, ReadOnlyGit};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

/// Settings added to those of [`ReadOnlyGit`] (the file monitor, the hooks and every filter
/// program the repository names are already off): no signing program, no background upkeep.
const MORE_SETTINGS: [&str; 4] = [
    "commit.gpgsign=false",
    "tag.gpgsign=false",
    "gc.auto=0",
    "maintenance.auto=false",
];
/// Variables that would point git at another repository, index or object store than `-C`.
const REDIRECTING_ENVIRONMENT: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
];

/// The checks the module makes on the target do not depend on the version of git (the paths are
/// read from the trees before anything is written), but the hardening of the commands needs git
/// to read settings from the environment: git 2.31 or later.
pub(super) fn require_modern_git(environment: GitEnvironment, limits: Limits) -> Result<()> {
    soyeht_process::require_config_environment(&environment(), limits)
        .map_err(|error| Error::Command(process_error(error)))
}

pub(super) struct Git {
    probe: Probe,
    hardened: ReadOnlyGit,
    root: PathBuf,
    limits: Limits,
}

impl Git {
    pub(super) fn open(directory: &Path, rules: &Rules) -> Result<Self> {
        Self::prepared(
            ReadOnlyGit::prepare_with,
            directory,
            rules.environment,
            rules.limits.command,
        )
    }

    /// For the commands that write the sender's files on this machine, where no filter driver
    /// runs: see [`ReadOnlyGit::prepare_arrival`].
    pub(super) fn open_arrival(
        directory: &Path,
        environment: GitEnvironment,
        limits: Limits,
    ) -> Result<Self> {
        Self::prepared(ReadOnlyGit::prepare_arrival, directory, environment, limits)
    }

    fn prepared(
        prepare: fn(&Probe, &Path, Limits) -> soyeht_process::Result<ReadOnlyGit>,
        directory: &Path,
        environment: GitEnvironment,
        limits: Limits,
    ) -> Result<Self> {
        let probe = environment();
        let hardened = prepare(&probe, directory, limits).map_err(process_error)?;
        Ok(Self {
            probe,
            hardened,
            root: directory.to_owned(),
            limits,
        })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn call<I, S>(&self, arguments: I) -> Call<'_>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        Call {
            git: self,
            arguments: arguments
                .into_iter()
                .map(|argument| argument.as_ref().to_owned())
                .collect(),
            index: None,
            input: None,
            environment: Vec::new(),
            settings: Vec::new(),
            limits: self.limits,
        }
    }
}

pub(super) struct Call<'a> {
    git: &'a Git,
    arguments: Vec<OsString>,
    index: Option<PathBuf>,
    input: Option<Vec<u8>>,
    environment: Vec<(String, String)>,
    settings: Vec<String>,
    limits: Limits,
}

impl Call<'_> {
    /// Reads and writes this index file, never the repository's own.
    pub(super) fn index(mut self, path: &Path) -> Self {
        self.index = Some(path.to_owned());
        self
    }

    pub(super) fn input(mut self, input: Vec<u8>) -> Self {
        self.input = Some(input);
        self
    }

    pub(super) fn env(mut self, name: &str, value: &str) -> Self {
        self.environment.push((name.to_owned(), value.to_owned()));
        self
    }

    /// One more `-c key=value` for this command.
    pub(super) fn setting(mut self, setting: &str) -> Self {
        self.settings.push(setting.to_owned());
        self
    }

    /// The command talks to a remote on the person's behalf, with the credentials their own git has
    /// and never a question to a person: no terminal prompt, no credential manager window, no ssh
    /// passphrase or host question (a command that needs one fails). `protocols` is what git's
    /// `GIT_ALLOW_PROTOCOL` takes, so a program-backed transport (`ext::`) is never spoken.
    /// `GIT_SSH_COMMAND` replaces the person's `core.sshCommand`: ssh keeps its own configuration
    /// and agent, and only its questions are gone. One place for every command that reaches a
    /// remote: the clone of a target, the fetch of a target, and the push of a source.
    pub(super) fn remote_access(self, protocols: &str) -> Self {
        self.env("GIT_ALLOW_PROTOCOL", protocols)
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
    }

    /// A deadline of its own, for the one command that waits on a network.
    pub(super) fn within(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    fn command(&self) -> Command {
        let mut command = self.git.hardened.command();
        for setting in MORE_SETTINGS {
            command.arg("-c").arg(setting);
        }
        for setting in &self.settings {
            command.arg("-c").arg(setting);
        }
        for name in REDIRECTING_ENVIRONMENT {
            command.env_remove(name);
        }
        command.env("GIT_TERMINAL_PROMPT", "0");
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        for (name, value) in &self.environment {
            command.env(name, value);
        }
        command.args(&self.arguments);
        command
    }

    /// Runs the command and returns its output whatever the exit status.
    pub(super) fn run_any(self) -> Result<Output> {
        let command = self.command();
        let limits = self.limits;
        let ran = match self.input {
            None => soyeht_process::run_git_with(&self.git.probe, command, limits),
            Some(input) => {
                soyeht_process::run_git_with_input(&self.git.probe, command, input, limits)
            }
        };
        ran.map_err(|error| Error::Command(process_error(error)))
    }

    /// Runs the command; an exit status other than success is a failure.
    pub(super) fn run(self) -> Result<Output> {
        let output = self.run_any()?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(Error::Command(crate::Error::CommandFailed))
        }
    }

    pub(super) fn succeeds(self) -> Result<bool> {
        Ok(self.run_any()?.status.success())
    }

    pub(super) fn text(self) -> Result<String> {
        text_of(self.run()?)
    }

    /// The NUL-terminated names the command printed, each as text.
    pub(super) fn names(self) -> Result<Vec<String>> {
        names_of(&self.run()?.stdout)
    }
}

/// The URL of the remote `origin`, which a move names so that a person's other clone can be found.
pub(super) fn origin_of(git: &Git) -> Result<String> {
    let origin = git.call(["remote", "get-url", "origin"]).run_any()?;
    if !origin.status.success() {
        return Err(super::Refusal::NoOrigin.into());
    }
    Ok(text_of(origin)?.trim().to_owned())
}

pub(super) fn text_of(output: Output) -> Result<String> {
    String::from_utf8(output.stdout).map_err(|_| Error::Command(crate::Error::InvalidUtf8))
}

/// A name git printed that is not text is a name that cannot be carried everywhere.
pub(super) fn names_of(bytes: &[u8]) -> Result<Vec<String>> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| {
            std::str::from_utf8(name)
                .map(str::to_owned)
                .map_err(|_| Error::UnsafePath(String::from_utf8_lossy(name).into_owned()))
        })
        .collect()
}

/// A full object name: 40 or 64 lower-case hexadecimal digits.
pub fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A move's id becomes part of reference names and of a folder name, so it is held to lower-case
/// letters, digits, `-` and `_`: two ids that differ by case are two folders on no system.
pub fn is_move_id(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
}

/// One entry of `git ls-tree -r -z`: `<mode> <type> <id>\t<path>`.
pub(super) struct TreeEntry<'a> {
    pub(super) mode: &'a str,
    pub(super) id: &'a str,
    pub(super) path: &'a str,
}

pub(super) fn tree_entries(listing: &str) -> Vec<TreeEntry<'_>> {
    listing
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut fields = meta.split(' ');
            let (mode, _kind, id) = (fields.next()?, fields.next()?, fields.next()?);
            Some(TreeEntry { mode, id, path })
        })
        .collect()
}
