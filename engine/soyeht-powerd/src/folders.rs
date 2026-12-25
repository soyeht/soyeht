//! The helper's own folders: who may own them, and how they are deleted when the app is
//! uninstalled (ADR 0193). Only a folder of the owner's that nobody else can write in, and only
//! the files directly in it; a link is never followed. The helper makes no folder inside them.

use std::{
    ffi::{CString, OsStr},
    fs::{self, File, OpenOptions},
    io,
    mem::MaybeUninit,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::Path,
};

/// Whether this is a folder of `owner`'s that no one else can put a file in.
pub fn is_private_to(metadata: &fs::Metadata, owner: u32) -> bool {
    metadata.is_dir() && metadata.uid() == owner && metadata.mode() & 0o022 == 0
}

/// Deletes `folder` and the files in it. A folder that is not there is done. One that is not a
/// folder private to `owner` is refused untouched, a link in its place included.
pub fn remove(folder: &Path, owner: u32) -> io::Result<()> {
    // One descriptor for the check and for every deletion: who can write in the folder above (on
    // macOS the group `daemon`, in `/var/run`) cannot put another folder in its place between them.
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(folder);
    let held = match opened {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        opened => opened?,
    };
    if !is_private_to(&held.metadata()?, owner) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the folder is not private to its owner",
        ));
    }
    // The names are read by path; each is looked at and deleted only in the folder held.
    for entry in fs::read_dir(folder)? {
        remove_file_in(&held, &entry?.file_name())?;
    }
    // By name: `rmdir` takes only an empty folder, and never a link.
    fs::remove_dir(folder)
}

/// Deletes the file or link `name` of the folder held open. A folder in there is not the
/// helper's and stays. It is refused before the call that deletes, because the super-user's
/// `unlink` takes a folder on some file systems of macOS.
fn remove_file_in(folder: &File, name: &OsStr) -> io::Result<()> {
    let name = CString::new(name.as_bytes())?;
    let mut status = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: the descriptor is open while `folder` lives, the name is NUL-terminated and
    // `status` is a place for one `stat`.
    let looked = unsafe {
        libc::fstatat(
            folder.as_raw_fd(),
            name.as_ptr(),
            status.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if looked != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so it filled the structure.
    let status = unsafe { status.assume_init() };
    if status.st_mode & libc::S_IFMT == libc::S_IFDIR {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "a folder inside is not the helper's",
        ));
    }
    // SAFETY: as above. Without `AT_REMOVEDIR` a link is removed as itself.
    if unsafe { libc::unlinkat(folder.as_raw_fd(), name.as_ptr(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
    };

    fn me() -> u32 {
        // SAFETY: `getuid` takes nothing and cannot fail.
        unsafe { libc::getuid() }
    }

    fn private(folder: PathBuf) -> PathBuf {
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        folder
    }

    fn scratch(name: &str) -> PathBuf {
        private(std::env::temp_dir().join(format!("powerd-folders-{name}-{}", std::process::id())))
    }

    #[test]
    fn a_folder_is_private_when_it_is_the_owners_and_nobody_else_can_write_in_it() {
        let root = scratch("mode");
        for (mode, wanted) in [(0o755, true), (0o700, true), (0o775, false), (0o777, false)] {
            fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
            let metadata = fs::symlink_metadata(&root).unwrap();
            assert_eq!(is_private_to(&metadata, me()), wanted, "mode {mode:o}");
        }
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let metadata = fs::symlink_metadata(&root).unwrap();
        assert!(!is_private_to(&metadata, me() + 1), "another owner");
        let link = root.join("link");
        symlink(&root, &link).unwrap();
        assert!(
            !is_private_to(&fs::symlink_metadata(&link).unwrap(), me()),
            "a link"
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_goes_with_its_files_and_a_link_in_it_is_not_followed() {
        let root = scratch("files");
        let folder = private(root.join("mine"));
        fs::write(folder.join("powerd.log"), "line").unwrap();
        let outside = private(root.join("outside"));
        fs::write(outside.join("keep"), "keep").unwrap();
        symlink(&outside, folder.join("to-a-folder")).unwrap();
        symlink(outside.join("keep"), folder.join("to-a-file")).unwrap();
        remove(&folder, me()).unwrap();
        assert!(!folder.exists());
        assert_eq!(fs::read_to_string(outside.join("keep")).unwrap(), "keep");
        remove(&folder, me()).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_private_or_holds_a_folder_is_left() {
        let root = scratch("refused");
        let folder = private(root.join("theirs"));
        fs::write(folder.join("keep"), "keep").unwrap();
        let link = root.join("link");
        symlink(&folder, &link).unwrap();
        assert!(remove(&link, me()).is_err(), "a link in the folder's place");
        assert!(remove(&folder, me() + 1).is_err(), "another owner");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(remove(&folder, me()).is_err(), "others can write in it");
        assert!(folder.join("keep").exists() && link.exists());
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_file(folder.join("keep")).unwrap();
        fs::create_dir(folder.join("inner")).unwrap();
        let refused = remove(&folder, me()).unwrap_err();
        assert_eq!(
            refused.kind(),
            io::ErrorKind::IsADirectory,
            "refused unread"
        );
        assert!(folder.join("inner").is_dir());
        fs::remove_dir_all(&root).unwrap();
    }
}
