//! The copies of the database a migration leaves in `backups/`: how one is named, and how many are
//! kept. Each is as large as the database was, so only the newest stay.

use crate::database::{SCHEMA_VERSION, Store};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

/// The backups that stay: the one of the last migration, and the one before it.
const KEPT: usize = 2;
/// The most one pass removes. A folder that holds more loses the rest at the next starts.
const REMOVED_AT_ONCE: usize = 100;

pub(crate) fn folder(directory: &Path) -> PathBuf {
    directory.join("backups")
}

/// The name of the copy made before the migration to `schema`.
pub(crate) fn file_name(schema: u32, id: Uuid) -> String {
    format!("before-v{schema}-{id}.db")
}

/// The schema in a name exactly as [`file_name`] writes it. Any other file is not ours.
fn schema_of(name: &str) -> Option<u32> {
    let (schema, id) = name
        .strip_prefix("before-v")?
        .strip_suffix(".db")?
        .split_once('-')?;
    // ignored: a part that is not a number, or not an id, is a file of someone else.
    let (schema, id) = (schema.parse().ok()?, Uuid::parse_str(id).ok()?);
    (file_name(schema, id) == name).then_some(schema)
}

/// The backups of a profile, by themselves: what works on them needs no store and no lock.
pub struct Backups {
    folder: PathBuf,
}

impl Store {
    /// `None` for a profile that never migrated: it has no backup. Also when `backups` is a link:
    /// what it points at may hold the backups of another profile.
    pub fn backups(&self) -> Option<Backups> {
        let folder = self.path.parent().map(folder)?;
        fs::symlink_metadata(&folder)
            .is_ok_and(|metadata| metadata.is_dir())
            .then_some(Backups { folder })
    }
}

impl Backups {
    /// Removes all but the [`KEPT`] newest. One that cannot be removed does not keep the others:
    /// the first failure is returned once every one was tried, and the next call tries it again.
    pub fn remove_old(&self) -> io::Result<()> {
        self.remove_old_with(|path| fs::remove_file(path))
    }

    fn remove_old_with(&self, remove: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
        let newest_first = self.newest_first()?;
        let old = newest_first.get(KEPT..).unwrap_or_default();
        // The oldest go first, so what a full pass leaves for the next one is the newest of them.
        let mut result = Ok(());
        for (_, _, path) in old.iter().rev().take(REMOVED_AT_ONCE) {
            result = result.and(remove(path));
        }
        result
    }

    /// Every backup, by schema and then by the time of its file, but not one of a schema this engine
    /// does not know: a newer engine made it, and here it would push out the copy just made. When one of them cannot be looked
    /// at, nobody can say which are the newest, and that is a failure.
    fn newest_first(&self) -> io::Result<Vec<(u32, SystemTime, PathBuf)>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let Some(schema) = entry.file_name().to_str().and_then(schema_of) else {
                continue;
            };
            if schema > SCHEMA_VERSION {
                continue;
            }
            // Of the entry itself: a link, or a folder, with such a name is not a backup.
            let metadata = entry.metadata()?;
            if metadata.is_file() {
                found.push((schema, metadata.modified()?, entry.path()));
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, time::Duration};

    /// A folder with one backup for each schema and age in seconds, which its content names.
    fn backups(made: &[(u32, u64)]) -> Backups {
        let folder = std::env::temp_dir().join(format!("soyeht-backups-{}", Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let now = SystemTime::now();
        for (schema, age) in made {
            let path = folder.join(file_name(*schema, Uuid::new_v4()));
            fs::write(&path, format!("v{schema} {age}")).unwrap();
            let file = fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(now - Duration::from_secs(*age)).unwrap();
        }
        Backups { folder }
    }

    fn left(backups: &Backups) -> Vec<String> {
        let mut left = fs::read_dir(&backups.folder)
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        left.sort();
        left
    }

    #[test]
    fn the_highest_schemas_stay_and_then_the_newest_files() {
        // The highest schema is the oldest file, as after a copy of the profile.
        let backups = backups(&[(9, 10), (41, 30), (42, 900), (41, 20), (40, 1)]);
        backups.remove_old().unwrap();
        assert_eq!(left(&backups), ["v41 20", "v42 900"]);
        backups.remove_old().unwrap();
        assert_eq!(left(&backups), ["v41 20", "v42 900"]);
        fs::remove_dir_all(backups.folder).unwrap();
    }

    #[test]
    fn a_backup_of_a_newer_schema_is_left_alone_and_pushes_out_none() {
        let now = SCHEMA_VERSION;
        // The folder of a profile that went back to an older engine, which has just migrated it.
        let backups = backups(&[
            (now + 2, 50),
            (now + 1, 40),
            (now, 0),
            (now - 1, 60),
            (now - 2, 70),
        ]);
        backups.remove_old().unwrap();
        let mut kept = [(now + 2, 50), (now + 1, 40), (now, 0), (now - 1, 60)]
            .map(|(schema, age)| format!("v{schema} {age}"));
        kept.sort();
        assert_eq!(left(&backups), kept);
        fs::remove_dir_all(backups.folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_backups_that_is_a_link_is_left_alone() {
        let shared = backups(&[(1, 0), (2, 0), (3, 0)]);
        let profile = std::env::temp_dir().join(format!("soyeht-linked-{}", Uuid::new_v4()));
        fs::create_dir(&profile).unwrap();
        let store = Store::open(&profile).unwrap();
        soyeht_platform::fs::symlink(&shared.folder, folder(&profile)).unwrap();
        assert!(store.backups().is_none());
        fs::remove_file(folder(&profile)).unwrap();
        fs::create_dir(folder(&profile)).unwrap();
        assert!(store.backups().is_some());
        fs::remove_dir_all(profile).unwrap();
        fs::remove_dir_all(shared.folder).unwrap();
    }

    #[test]
    fn a_name_is_a_backup_only_in_the_exact_form() {
        let id = "3f2504e0-4f89-41d3-9a0c-0305e82c3301";
        assert_eq!(schema_of(&format!("before-v42-{id}.db")), Some(42));
        for name in [
            format!("before-v042-{id}.db"),
            format!("before-v+42-{id}.db"),
            format!("before-v-{id}.db"),
            format!("before-v99999999999-{id}.db"),
            format!("before-v42-{}.db", id.to_uppercase()),
            format!("before-v42-{}.db", id.replace('-', "")),
            format!("before-v42-{{{id}}}.db"),
            format!("before-v42-{id}.db-journal"),
            format!("before-v42-{id}.db.old"),
            format!("Before-v42-{id}.db"),
            format!("my-before-v42-{id}.db"),
            "before-v42.db".into(),
            "before-v42-monday.db".into(),
        ] {
            assert_eq!(schema_of(&name), None, "{name}");
        }
    }

    #[test]
    fn a_backup_that_cannot_be_removed_does_not_keep_the_others() {
        let backups = backups(&[(38, 0), (39, 0), (40, 0), (41, 0), (42, 0)]);
        let tried = RefCell::new(0);
        let failed = backups.remove_old_with(|path| {
            *tried.borrow_mut() += 1;
            if fs::read_to_string(path)?.starts_with("v39") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            fs::remove_file(path)
        });
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(tried.into_inner(), 3);
        assert_eq!(left(&backups), ["v39 0", "v41 0", "v42 0"]);
        backups.remove_old().unwrap();
        assert_eq!(left(&backups), ["v41 0", "v42 0"]);
        fs::remove_dir_all(backups.folder).unwrap();
    }

    #[test]
    fn one_pass_is_bounded_and_takes_the_oldest() {
        let count = REMOVED_AT_ONCE as u64 + 4;
        let many = (0..count).map(|age| (7, age)).collect::<Vec<_>>();
        let backups = backups(&many);
        backups.remove_old().unwrap();
        assert_eq!(left(&backups), ["v7 0", "v7 1", "v7 2", "v7 3"]);
        backups.remove_old().unwrap();
        assert_eq!(left(&backups), ["v7 0", "v7 1"]);
        fs::remove_dir_all(backups.folder).unwrap();
    }
}
