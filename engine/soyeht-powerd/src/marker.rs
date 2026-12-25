//! The marker file: it exists while the flag on the system is one the helper set (see
//! [`crate::controller`]). It lives in a folder only root can write, and it outlives a reboot,
//! because the flag does.

use crate::controller::Marker;
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};

pub struct FileMarker {
    path: PathBuf,
}

impl FileMarker {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Marker for FileMarker {
    fn exists(&self) -> bool {
        // A link or any other kind of file counts too: the helper never follows what it did not make.
        fs::symlink_metadata(&self.path).is_ok()
    }

    fn write(&mut self) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.path)?;
        writeln!(file, "{}", std::process::id())?;
        // On the disk before the flag is set, so a crash after it still finds the marker.
        file.sync_all()
    }

    fn remove(&mut self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_exists_between_write_and_remove() {
        let directory = std::env::temp_dir().join(format!("soyeht-marker-{}", std::process::id()));
        let mut marker = FileMarker::new(directory.join("nested/set-by-powerd"));
        assert!(!marker.exists());
        marker.write().unwrap();
        assert!(marker.exists());
        marker.write().unwrap();
        marker.remove().unwrap();
        assert!(!marker.exists());
        marker.remove().unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_link_in_the_marker_place_is_not_followed() {
        let directory =
            std::env::temp_dir().join(format!("soyeht-marker-link-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("target");
        fs::write(&target, "keep").unwrap();
        let path = directory.join("marker");
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let mut marker = FileMarker::new(path);
        assert!(marker.exists());
        assert!(marker.write().is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
        fs::remove_dir_all(directory).unwrap();
    }
}
