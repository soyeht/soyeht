//! Text access for agents. The path an agent supplies is resolved first (`locate`), and has to lead
//! into the pane's folder. The file is then opened by the resolved path, no component of which
//! follows a symlink. Atomic replacement never truncates another hard link.
use crate::errors::{self, Error, Result};
use soyeht_protocol::limits;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

#[cfg(unix)]
#[path = "filesystem/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "filesystem/windows.rs"]
mod system;

use system::{Attributes, Directory, Name};

/// A finished temporary file, ready to take the place of `target`.
struct Replacement<'a> {
    directory: &'a Directory,
    temporary: &'a Name,
    file: &'a File,
    attributes: &'a Attributes,
    target: &'a Name,
}

fn invalid(message: &'static str) -> Error {
    errors::invalid(message)
}

/// The directory holding `path` (every folder below `root` opened without following a link)
/// and the file's name in it.
fn parent(root: &Path, path: &Path) -> Result<(Directory, Name)> {
    if !root.is_absolute() || !path.is_absolute() {
        return Err(invalid("absolute paths are required"));
    }
    let relative = path
        .strip_prefix(root)
        .map_err(|_| invalid("path is outside the worktree"))?;
    let mut parts = relative.components().collect::<Vec<_>>();
    let Some(Component::Normal(leaf)) = parts.pop() else {
        return Err(invalid("a file inside the worktree is required"));
    };
    if parts
        .iter()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(invalid("parent traversal is not allowed"));
    }
    let directory = system::open_directory(root.components().chain(parts))?;
    Ok((directory, system::name(leaf)?))
}

/// Whether `path` lies in a repository's own control folder (`.git`, at any depth, in any case).
/// An agent that may edit the project's files may not edit these: a hook, a setting that names a
/// program, or the file that points a worktree at its repository run code the next time git is
/// started, outside every permission the agent was given. Windows reads `.git.` and `GIT~1` as
/// the same folder, and an NTFS name may carry a stream (`.git::$INDEX_ALLOCATION` is the folder
/// itself), so a component is cut at its first `:` before it is compared, and on Windows any name
/// with a `:` is refused.
///
/// What this does not cover: files written by the agent's own tools (a shell, an adapter's editor),
/// which the engine does not see; a control folder with another name (`GIT_DIR`, a separate git
/// directory inside the root); and a hook folder that is tracked in the repository (`.githooks`,
/// `.husky`) which a setting points git to.
pub fn is_repository_control(root: &Path, path: &Path) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.components().any(|part| match part {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            if cfg!(windows) && name.contains(':') {
                return true;
            }
            let base = name.split(':').next().unwrap_or_default();
            let base = base.trim_end_matches(['.', ' ']);
            base.eq_ignore_ascii_case(".git") || base.eq_ignore_ascii_case("git~1")
        }
        _ => false,
    })
}

/// What a write into a repository's control folder is told. Kept apart so that the effect answers
/// the agent with the same code whichever of the two checks refused.
const CONTROL_REFUSAL: &str = "A repository's .git folder is not written by an agent";

pub(crate) fn control_refusal() -> Error {
    invalid(CONTROL_REFUSAL)
}

/// What a write is told whose path led to another file when it was decided.
const MOVED_REFUSAL: &str = "The path leads to another place than when the write was decided";

/// Why a write was refused for where it goes, as the log says it. `None` for any other failure.
pub(crate) fn refusal_reason(error: &Error) -> Option<&'static str> {
    match error {
        Error::InvalidParams(message) if message == CONTROL_REFUSAL => Some("git_folder"),
        Error::InvalidParams(message) if message == MOVED_REFUSAL => Some("moved"),
        _ => None,
    }
}

/// The file that `path` really names, or `None` when that is not inside `root`, the pane's folder.
/// `root` is canonical since the pane was made, and is not resolved again: a link in its place is
/// another folder. The file itself may be missing, its folder not.
fn real_path(root: &Path, path: &Path) -> Result<Option<PathBuf>> {
    crate::disk_walk::refuse_under_lock("the lookup of an agent's file")?;
    if !path.is_absolute() {
        return Err(invalid("Agent file path must be absolute"));
    }
    let real = match soyeht_platform::fs::canonicalize(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(invalid("a file inside the worktree is required"));
            };
            soyeht_platform::fs::canonicalize(folder).map(|folder| folder.join(name))
        }
        real => real,
    };
    match real {
        Ok(real) => Ok(real.starts_with(root).then_some(real)),
        Err(error) if path.starts_with(root) => Err(error.into()),
        // ignored: A path outside the folder is told the same whether it exists or not.
        Err(_) => Ok(None),
    }
}

/// The file that `path` names, by whatever spelling: a project is often opened through a link, and
/// its agent may know it by that name. The refusal says which folder the agent has.
pub(crate) fn locate(root: &Path, path: &Path) -> Result<PathBuf> {
    real_path(root, path)?.ok_or_else(|| {
        errors::invalid(format!(
            "The path does not lead into the folder of this agent, {}",
            root.display()
        ))
    })
}

/// [`locate`], for a file to be written.
pub(crate) fn locate_to_write(root: &Path, path: &Path) -> Result<PathBuf> {
    let real = locate(root, path)?;
    if is_repository_control(root, &real) {
        return Err(control_refusal());
    }
    Ok(real)
}

/// Refuses a write to `located`, which [`locate_to_write`] gave, if a part of it became a link
/// since: what was decided for the first place is not written to the second.
pub(crate) fn require_unmoved(root: &Path, located: &Path) -> Result<()> {
    match real_path(root, located)? {
        Some(real) if real == located => Ok(()),
        Some(real) if is_repository_control(root, &real) => Err(control_refusal()),
        _ => Err(invalid(MOVED_REFUSAL)),
    }
}

pub fn read(root: &Path, path: &Path) -> Result<String> {
    let (directory, leaf) = parent(root, path)?;
    let file = system::open_file(&directory, &leaf)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("text access requires a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(limits::ACP_MESSAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limits::ACP_MESSAGE_BYTES {
        return Err(invalid("text file exceeds 1 MiB"));
    }
    String::from_utf8(bytes).map_err(|_| invalid("text file is not UTF-8"))
}

pub fn permits_edit(root: &Path, path: &Path) -> bool {
    if is_repository_control(root, path) {
        return false;
    }
    let Ok((directory, leaf)) = parent(root, path) else {
        return false;
    };
    match system::open_file(&directory, &leaf) {
        Ok(file) => file.metadata().is_ok_and(|m| m.is_file()),
        Err(Error::Io(error)) => error.kind() == io::ErrorKind::NotFound,
        // ignored: A file that cannot be opened for any other reason cannot be used as an existing file.
        Err(_) => false,
    }
}

pub fn write(root: &Path, path: &Path, content: &str) -> Result<()> {
    write_with_key(root, path, content, &Uuid::new_v4().to_string())
}

pub fn write_with_key(root: &Path, path: &Path, content: &str, operation: &str) -> Result<()> {
    // The effect refuses these first; this is the check that holds for any other caller.
    if is_repository_control(root, path) {
        return Err(control_refusal());
    }
    let operation =
        Uuid::parse_str(operation).map_err(|_| invalid("invalid write operation identity"))?;
    if content.len() > limits::ACP_MESSAGE_BYTES {
        return Err(invalid("text content exceeds 1 MiB"));
    }
    let (directory, leaf) = parent(root, path)?;
    let attributes = match system::open_file(&directory, &leaf) {
        Ok(file) => {
            if !file.metadata()?.is_file() {
                return Err(invalid("text access requires a regular file"));
            }
            system::attributes(&file)?
        }
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            system::new_attributes()
        }
        Err(error) => return Err(error),
    };
    let temporary = system::name(format!(".soyeht-write-{operation}").as_ref())?;
    let mut file = system::create_exclusive(&directory, &temporary)?;
    let result = (|| {
        file.write_all(content.as_bytes())?;
        system::replace(&Replacement {
            directory: &directory,
            temporary: &temporary,
            file: &file,
            attributes: &attributes,
            target: &leaf,
        })
    })();
    if result.is_err() {
        system::discard(&directory, &temporary);
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};
    struct Directory(PathBuf);
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> (Directory, PathBuf, PathBuf) {
        let fixture = Directory(std::env::temp_dir().join(format!("sn-files-{}", Uuid::new_v4())));
        fs::create_dir_all(fixture.0.join("work")).unwrap();
        let base = soyeht_platform::fs::canonicalize(&fixture.0).unwrap();
        let root = base.join("work");
        let outside = base.join("outside");
        fs::write(&outside, "private").unwrap();
        (fixture, root, outside)
    }

    /// Neither reading nor writing any of `paths` may succeed.
    fn assert_refused(root: &Path, paths: &[&Path]) {
        for path in paths {
            assert!(read(root, path).is_err());
            assert!(write(root, path, "changed").is_err());
        }
    }

    fn assert_no_temporary_left(root: &Path) {
        assert!(!fs::read_dir(root).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".soyeht-write-")
        }));
    }

    #[test]
    fn parent_traversal_and_paths_outside_the_root_are_rejected_without_changing_the_target() {
        let (_fixture, root, outside) = fixture();
        assert_refused(&root, &[&outside, &root.join("../outside")]);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "private");
    }

    #[test]
    fn a_repository_control_folder_is_never_written() {
        let (_fixture, root, _) = fixture();
        fs::create_dir_all(root.join(".git/hooks")).unwrap();
        fs::create_dir_all(root.join("vendor/inner/.git")).unwrap();
        fs::create_dir_all(root.join("linked")).unwrap();
        fs::write(root.join("linked/.git"), "gitdir: elsewhere\n").unwrap();
        let hook = root.join(".git/hooks/pre-commit");
        for path in [
            root.join(".git/config"),
            hook.clone(),
            root.join(".GIT/config"),
            root.join(".git."),
            root.join("GIT~1/config"),
            root.join(".git::$INDEX_ALLOCATION/config"),
            root.join(".git:stream"),
            root.join("sub/.GIT::$DATA"),
            root.join("vendor/inner/.git/config"),
            root.join("linked/.git"),
        ] {
            assert!(is_repository_control(&root, &path), "{}", path.display());
            assert!(!permits_edit(&root, &path), "{}", path.display());
        }
        assert!(!hook.exists());
        assert_eq!(
            fs::read_to_string(root.join("linked/.git")).unwrap(),
            "gitdir: elsewhere\n"
        );
        // Files that only look like it are ordinary files.
        for name in [".gitignore", ".github", "git", "legit.rs"] {
            assert!(permits_edit(&root, &root.join(name)), "{name}");
        }
        write(&root, &root.join(".gitignore"), "target\n").unwrap();
    }

    #[test]
    fn the_write_itself_refuses_a_repository_control_folder() {
        let (_fixture, root, _) = fixture();
        fs::create_dir_all(root.join(".git/hooks")).unwrap();
        for path in [
            root.join(".git/hooks/pre-commit"),
            root.join("sub/.GIT/config"),
            root.join(".git::$INDEX_ALLOCATION/config"),
        ] {
            let refused = write(&root, &path, "#!/bin/sh\n").unwrap_err();
            assert_eq!(
                refusal_reason(&refused),
                Some("git_folder"),
                "{}: {refused}",
                path.display()
            );
            assert!(!path.exists(), "{}", path.display());
        }
        let other = invalid("path is outside the worktree");
        assert_eq!(refusal_reason(&other), None);
        assert_no_temporary_left(&root);
    }

    #[test]
    fn where_a_path_leads_is_not_asked_under_the_lock() {
        let (_fixture, root, _) = fixture();
        let _held = soyeht_process::forbid("Core");
        let file = root.join("note.txt");
        for refused in [
            locate(&root, &file).err(),
            require_unmoved(&root, &file).err(),
        ] {
            let refused = std::error::Error::source(&refused.unwrap())
                .unwrap()
                .to_string();
            assert!(refused.contains("the Core lock is held"), "{refused}");
        }
    }

    #[test]
    fn a_new_file_is_created_and_replaced_atomically() {
        let (_fixture, root, _) = fixture();
        let file = root.join("note.txt");
        write(&root, &file, "first").unwrap();
        assert_eq!(read(&root, &file).unwrap(), "first");
        write(&root, &file, "second").unwrap();
        assert_eq!(read(&root, &file).unwrap(), "second");
        assert!(permits_edit(&root, &file));
        assert!(permits_edit(&root, &root.join("missing.txt")));
        assert_no_temporary_left(&root);
    }

    #[test]
    fn symlinks_and_hard_links_never_change_the_target() {
        use soyeht_platform::fs::symlink;
        let (_fixture, root, outside) = fixture();
        let base = outside.parent().unwrap();
        symlink(base, root.join("link")).unwrap();
        symlink(&outside, root.join("file-link")).unwrap();
        assert_refused(
            &root,
            &[&root.join("link/outside"), &root.join("file-link")],
        );
        assert_eq!(fs::read_to_string(&outside).unwrap(), "private");
        let file = root.join("run.sh");
        fs::hard_link(&outside, &file).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        write(&root, &file, "new").unwrap();
        assert_eq!(read(&root, &file).unwrap(), "new");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "private");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        assert_no_temporary_left(&root);
    }
}
