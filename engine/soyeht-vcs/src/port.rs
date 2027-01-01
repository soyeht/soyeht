use crate::{Error, Result};
use soyeht_platform::git::Probe;
use soyeht_process::Output;
use std::{
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

const COMMAND_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
/// A hung git (a stuck lock, a network filesystem) is killed after this long.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

pub trait CommandPort: Send + Sync {
    /// The git of one inspection and the search path it runs with, which the caller asks for once
    /// and hands to the commands below.
    fn probe(&self) -> Probe;
    fn repository_root(&self, git: &Probe, workspace: &Path) -> Result<PathBuf>;
    fn head_commit(&self, git: &Probe, repository: &Path) -> Result<Option<String>>;
    fn head_file(
        &self,
        git: &Probe,
        repository: &Path,
        commit: &str,
        path: &Path,
    ) -> Result<Option<String>>;
    fn blame(&self, git: &Probe, repository: &Path, commit: &str, path: &Path) -> Result<String>;
}

/// Where the caller has git and the programs git starts looked up. It is asked once for each
/// inspection, off the caller's locks: the answer may wait for a shell.
pub type GitEnvironment = fn() -> Probe;

pub struct SystemGit(pub GitEnvironment);

/// A folder and the hardened git prepared to read it.
struct Folder<'a> {
    probe: &'a Probe,
    git: soyeht_process::ReadOnlyGit,
}

impl<'a> Folder<'a> {
    fn open(probe: &'a Probe, path: &Path) -> Result<Self> {
        let limits = soyeht_process::Limits::new(COMMAND_TIMEOUT, COMMAND_OUTPUT_BYTES);
        let git = soyeht_process::ReadOnlyGit::prepare_with(probe, path, limits)
            .map_err(process_error)?;
        Ok(Self { probe, git })
    }
}

impl CommandPort for SystemGit {
    fn probe(&self) -> Probe {
        (self.0)()
    }

    fn repository_root(&self, git: &Probe, workspace: &Path) -> Result<PathBuf> {
        let workspace =
            soyeht_platform::fs::canonicalize(workspace).map_err(|_| Error::InvalidRepository)?;
        // A folder with no repository above it is answered without starting git.
        if !workspace
            .ancestors()
            .any(|directory| directory.join(".git").exists())
        {
            return Err(Error::InvalidRepository);
        }
        let folder = Folder::open(git, &workspace)?;
        let output = run(
            &folder,
            [
                OsString::from("rev-parse"),
                OsString::from("--show-toplevel"),
            ],
        )?;
        let root = text(output)?.trim().to_owned();
        let root = soyeht_platform::fs::canonicalize(Path::new(&root))
            .map_err(|_| Error::InvalidRepository)?;
        workspace
            .starts_with(&root)
            .then_some(root)
            .ok_or(Error::InvalidRepository)
    }

    fn head_commit(&self, git: &Probe, repository: &Path) -> Result<Option<String>> {
        let repository = Folder::open(git, repository)?;
        let output = run_allow_failure(
            &repository,
            [
                OsString::from("rev-parse"),
                OsString::from("--verify"),
                OsString::from("HEAD^{commit}"),
            ],
        )?;
        if !output.status.success() {
            return Ok(None);
        }
        let oid = text(output)?.trim().to_owned();
        if oid.is_empty() {
            return Err(Error::CommandFailed);
        }
        Ok(Some(oid))
    }

    fn head_file(
        &self,
        git: &Probe,
        repository: &Path,
        commit: &str,
        path: &Path,
    ) -> Result<Option<String>> {
        let path = git_path(path)?;
        let repository = Folder::open(git, repository)?;
        if !head_has_file(&repository, commit, &path)? {
            return Ok(None);
        }
        let output = run(
            &repository,
            [
                OsString::from("cat-file"),
                OsString::from("blob"),
                OsString::from(format!("{commit}:{path}")),
            ],
        )?;
        text(output).map(Some)
    }

    fn blame(&self, git: &Probe, repository: &Path, commit: &str, path: &Path) -> Result<String> {
        let path = git_path(path)?;
        let folder = Folder::open(git, repository)?;
        text(run(
            &folder,
            [
                OsString::from("blame"),
                // The folder's own configuration may name a filter program for a path; blame
                // reads the file as it is stored.
                OsString::from("--no-textconv"),
                OsString::from("--line-porcelain"),
                OsString::from(commit),
                OsString::from("--"),
                OsString::from(path),
            ],
        )?)
    }
}

/// Whether the commit has a regular file at `path`: folders, links and submodules have no text.
fn head_has_file(repository: &Folder, commit: &str, path: &str) -> Result<bool> {
    let output = run(
        repository,
        [
            OsString::from("ls-tree"),
            OsString::from("-z"),
            OsString::from("--full-tree"),
            OsString::from(commit),
            OsString::from("--"),
            OsString::from(path),
        ],
    )?;
    // `<mode> <type> <object>\t<path>`
    let mut fields = output.stdout.split(|byte| *byte == b' ');
    Ok(matches!(fields.next(), Some(b"100644" | b"100755")) && fields.next() == Some(b"blob"))
}

/// The relative `path` in git's form, with `/` between its parts on every system. A `\` that is
/// part of a name, which only Windows does not allow, stays.
fn git_path(path: &Path) -> Result<String> {
    if path.as_os_str().is_empty() {
        return Err(Error::InvalidPath);
    }
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(segment) => {
                parts.push(segment.to_str().ok_or(Error::InvalidUtf8)?);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::InvalidPath);
            }
        }
    }
    if parts.is_empty() {
        return Err(Error::InvalidPath);
    }
    Ok(parts.join("/"))
}

fn run<I, S>(repository: &Folder, arguments: I) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = run_allow_failure(repository, arguments)?;
    output
        .status
        .success()
        .then_some(output)
        .ok_or(Error::CommandFailed)
}

fn run_allow_failure<I, S>(repository: &Folder, arguments: I) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = repository.git.command();
    command.args(arguments);
    run_git(repository.probe, command)
}

fn run_git(probe: &Probe, command: Command) -> Result<Output> {
    soyeht_process::run_git_with(
        probe,
        command,
        soyeht_process::Limits::new(COMMAND_TIMEOUT, COMMAND_OUTPUT_BYTES),
    )
    .map_err(process_error)
}

pub(crate) fn process_error(error: soyeht_process::Error) -> Error {
    match error {
        soyeht_process::Error::GitUnavailable => Error::GitUnavailable,
        soyeht_process::Error::GitTooOld { found } => Error::GitTooOld { found },
        soyeht_process::Error::Spawn { .. } | soyeht_process::Error::UnderLock { .. } => {
            Error::CommandUnavailable
        }
        soyeht_process::Error::TimedOut { .. } => Error::TimedOut,
        soyeht_process::Error::OutputTooLarge { .. } => Error::OutputTooLarge,
        soyeht_process::Error::Cancelled { .. }
        | soyeht_process::Error::Wait { .. }
        | soyeht_process::Error::Read { .. }
        | soyeht_process::Error::Write { .. } => Error::CommandFailed,
    }
}

fn text(output: Output) -> Result<String> {
    String::from_utf8(output.stdout).map_err(|_| Error::InvalidUtf8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn git_path_normalizes_separators_and_rejects_unsafe_components() {
        assert_eq!(git_path(Path::new("src/lib.rs")), Ok("src/lib.rs".into()));
        let native = if cfg!(windows) {
            "packages/app/src/lib.rs"
        } else {
            r"packages\app\src/lib.rs"
        };
        let mixed = Path::new(r"packages\app\src/lib.rs");
        assert_eq!(git_path(mixed), Ok(native.into()));
        assert_eq!(git_path(Path::new("./src/lib.rs")), Ok("src/lib.rs".into()));
        for invalid in ["../outside", "/outside", "", "."] {
            assert_eq!(
                git_path(Path::new(invalid)),
                Err(Error::InvalidPath),
                "{invalid}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn git_is_not_started_without_the_command_line_tools() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("soyeht-vcs-no-clt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        let launcher = root.join("usr/bin/git");
        let marker = root.join("ran");
        fs::write(
            &launcher,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let probe = Probe {
            launcher: Some(launcher),
            path: root.join("usr/bin").into_os_string(),
            developer_dir: None,
            select_link: root.join("xcode_select_link"),
            default_tools: root.join("Library/CommandLineTools"),
        };
        let result = run_git(&probe, Command::new("git"));
        let started = marker.exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(matches!(result, Err(Error::GitUnavailable)));
        assert!(!started, "the launcher must never start");
    }

    #[test]
    fn repository_root_requires_the_workspace_to_be_inside_git() {
        let directory =
            std::env::temp_dir().join(format!("soyeht-vcs-no-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let result = SystemGit(Probe::system).repository_root(&Probe::system(), &directory);
        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(result, Err(Error::InvalidRepository));
    }

    #[cfg(unix)]
    #[test]
    fn blame_does_not_run_a_filter_program_the_repository_names() {
        let root = std::env::temp_dir().join(format!("soyeht-vcs-textconv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let marker = root.join("filter-ran");
        let git = |arguments: &[&str]| {
            let output = Command::new("git")
                .current_dir(&root)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{arguments:?}");
        };
        git(&["init", "-q"]);
        fs::write(root.join(".gitattributes"), "*.bin diff=probe\n").unwrap();
        fs::write(root.join("a.bin"), "one\ntwo\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "baseline"]);
        let filter = format!("sh -c 'touch \"{}\"; cat \"$1\"' --", marker.display());
        git(&["config", "diff.probe.textconv", &filter]);

        let blame =
            SystemGit(Probe::system).blame(&Probe::system(), &root, "HEAD", Path::new("a.bin"));
        let ran = marker.exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(blame.unwrap().contains("\tone\n"));
        assert!(!ran, "the filter program must not run");
    }

    #[test]
    fn git_too_old_is_kept_distinct_from_git_unavailable() {
        let found = "git version 2.25.0".to_owned();
        let input = soyeht_process::Error::GitTooOld {
            found: found.clone(),
        };
        let error = process_error(input);
        assert_eq!(error, Error::GitTooOld { found });
        let message = error.to_string();
        assert!(message.contains("2.31"), "{message}");
        assert!(message.contains("git version 2.25.0"), "{message}");
        assert!(!message.contains("did not start it"), "{message}");
    }
}
