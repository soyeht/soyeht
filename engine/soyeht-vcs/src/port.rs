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

pub trait CommandPort: Send {
    /// The git of one inspection and the search path it runs with, which the caller asks for once
    /// and hands to the commands below.
    fn probe(&mut self) -> Probe;
    fn repository_root(&mut self, git: &Probe, workspace: &Path) -> Result<PathBuf>;
    fn head_file(&mut self, git: &Probe, repository: &Path, path: &Path) -> Result<Option<String>>;
    fn blame(&mut self, git: &Probe, repository: &Path, path: &Path) -> Result<String>;
}

/// Where the caller has git and the programs git starts looked up. It is asked once for each
/// inspection, off the caller's locks: the answer may wait for a shell.
pub type GitEnvironment = fn() -> Probe;

pub struct SystemGit(pub GitEnvironment);

/// A folder and the git that reads it.
struct Folder<'a> {
    probe: &'a Probe,
    path: &'a Path,
}

impl CommandPort for SystemGit {
    fn probe(&mut self) -> Probe {
        (self.0)()
    }

    fn repository_root(&mut self, git: &Probe, workspace: &Path) -> Result<PathBuf> {
        let workspace =
            soyeht_platform::fs::canonicalize(workspace).map_err(|_| Error::InvalidRepository)?;
        // A folder with no repository above it is answered without starting git.
        if !workspace
            .ancestors()
            .any(|directory| directory.join(".git").exists())
        {
            return Err(Error::InvalidRepository);
        }
        let output = run(
            &Folder {
                probe: git,
                path: &workspace,
            },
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

    fn head_file(&mut self, git: &Probe, repository: &Path, path: &Path) -> Result<Option<String>> {
        validate_relative(path)?;
        let repository = Folder {
            probe: git,
            path: repository,
        };
        if !has_head(&repository)? || !head_has_path(&repository, path)? {
            return Ok(None);
        }
        let spec = object_spec(path)?;
        let output = run(
            &repository,
            [OsString::from("cat-file"), OsString::from("blob"), spec],
        )?;
        text(output).map(Some)
    }

    fn blame(&mut self, git: &Probe, repository: &Path, path: &Path) -> Result<String> {
        validate_relative(path)?;
        text(run(
            &Folder {
                probe: git,
                path: repository,
            },
            [
                OsString::from("blame"),
                // The folder's own configuration may name a filter program for a path; blame
                // reads the file as it is stored.
                OsString::from("--no-textconv"),
                OsString::from("--line-porcelain"),
                OsString::from("HEAD"),
                OsString::from("--"),
                path.as_os_str().to_owned(),
            ],
        )?)
    }
}

fn has_head(repository: &Folder) -> Result<bool> {
    let output = run_allow_failure(
        repository,
        [
            OsString::from("rev-parse"),
            OsString::from("--verify"),
            OsString::from("HEAD^{commit}"),
        ],
    )?;
    Ok(output.status.success())
}

fn head_has_path(repository: &Folder, path: &Path) -> Result<bool> {
    let output = run(
        repository,
        [
            OsString::from("ls-tree"),
            OsString::from("-z"),
            OsString::from("--full-tree"),
            OsString::from("HEAD"),
            OsString::from("--"),
            path.as_os_str().to_owned(),
        ],
    )?;
    Ok(!output.stdout.is_empty())
}

fn object_spec(path: &Path) -> Result<OsString> {
    let mut spec = String::from("HEAD:");
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                if spec.len() > "HEAD:".len() {
                    spec.push('/');
                }
                spec.push_str(part.to_str().ok_or(Error::InvalidUtf8)?);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::InvalidPath);
            }
        }
    }
    if spec.len() == "HEAD:".len() {
        return Err(Error::InvalidPath);
    }
    Ok(OsString::from(spec))
}

fn validate_relative(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty()
        || path.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(Error::InvalidPath);
    }
    Ok(())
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
    let limits = soyeht_process::Limits::new(COMMAND_TIMEOUT, COMMAND_OUTPUT_BYTES);
    let mut command =
        soyeht_process::ReadOnlyGit::prepare_with(repository.probe, repository.path, limits)
            .map_err(process_error)?
            .command();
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
        soyeht_process::Error::GitTooOld { .. } => Error::GitUnavailable,
        soyeht_process::Error::Spawn { .. } | soyeht_process::Error::UnderLock { .. } => {
            Error::CommandUnavailable
        }
        soyeht_process::Error::TimedOut { .. } => Error::TimedOut,
        soyeht_process::Error::OutputTooLarge { .. } => Error::OutputTooLarge,
        soyeht_process::Error::Wait { .. }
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
    fn path_validation_is_component_based() {
        assert!(validate_relative(Path::new("src/lib.rs")).is_ok());
        assert_eq!(
            validate_relative(Path::new("../outside")),
            Err(Error::InvalidPath)
        );
        assert_eq!(
            validate_relative(Path::new("/outside")),
            Err(Error::InvalidPath)
        );
        assert_eq!(validate_relative(Path::new("")), Err(Error::InvalidPath));
    }

    #[test]
    fn object_spec_uses_forward_slashes_and_rejects_empty_or_escaping_paths() {
        let joined = Path::new("nested").join("src").join("lib.rs");
        assert_eq!(
            object_spec(&joined).unwrap(),
            OsString::from("HEAD:nested/src/lib.rs")
        );
        assert_eq!(
            object_spec(Path::new("./nested/src/lib.rs")).unwrap(),
            OsString::from("HEAD:nested/src/lib.rs")
        );
        assert_eq!(object_spec(Path::new(".")), Err(Error::InvalidPath));
        assert_eq!(object_spec(Path::new("../a")), Err(Error::InvalidPath));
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

        let blame = SystemGit(Probe::system).blame(&Probe::system(), &root, Path::new("a.bin"));
        let ran = marker.exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(blame.unwrap().contains("\tone\n"));
        assert!(!ran, "the filter program must not run");
    }
}
