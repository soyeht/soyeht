//! The helper's own folders: who may own them, and how they are deleted when the app is
//! uninstalled (ADR 0193). Only a folder of the owner's that nobody else can write in, and only
//! the files directly in it; a link is never followed. The helper makes no folder inside them.

use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

/// Whether this is a folder of `owner`'s that no one else can put a file in.
pub fn is_private_to(metadata: &fs::Metadata, owner: u32) -> bool {
    metadata.is_dir() && metadata.uid() == owner && metadata.mode() & 0o022 == 0
}

/// Deletes `folder` and the files in it. A folder that is not there is done. One that is not a
/// folder private to `owner` is refused untouched, a link in its place included.
pub fn remove(folder: &Path, owner: u32) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        metadata => metadata?,
    };
    if !is_private_to(&metadata, owner) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the folder is not private to its owner",
        ));
    }
    for entry in fs::read_dir(folder)? {
        // A link is removed as itself. A folder in here is not the helper's: it fails and stays.
        fs::remove_file(entry?.path())?;
    }
    fs::remove_dir(folder)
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
        assert!(remove(&folder, me()).is_err(), "a folder inside");
        assert!(folder.join("inner").is_dir());
        fs::remove_dir_all(&root).unwrap();
    }
}
