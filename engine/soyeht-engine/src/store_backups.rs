//! The old backups of the database, removed after a start that opened the store and, when it had to,
//! migrated it. `soyeht_store::backups` says which stay. A start that fails removes nothing.

use crate::{core::Core, errors};
use std::sync::Arc;

/// The job, and what the test hook is told at its disk work.
const JOB: &str = "store_backups";

/// Starts the removal. It is a job, because a large file can take a disk long to remove (ADR 0079),
/// and the start does not wait for it. A failure is logged as any job's is, by its kind; the next
/// start tries again.
pub(crate) fn remove_old(core: &mut Core) {
    let Some(backups) = core.store.backups() else {
        return;
    };
    let hooks = Arc::clone(&core.hooks);
    core.background.run_alone(JOB);
    let started = core.spawn_background(
        JOB.into(),
        move || {
            hooks.before_disk_work(JOB);
            backups.remove_old().map_err(errors::io)
        },
        |_, removed| removed,
    );
    errors::log_if_failed("engine.store_backups_not_started", started);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Hooks;
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{Mutex, mpsc},
        time::{Duration, Instant},
    };
    use uuid::Uuid;

    /// A profile folder with five backups. Each holds its schema.
    fn profile_with_five_backups() -> PathBuf {
        let directory = std::env::temp_dir().join(format!("soyeht-old-{}", Uuid::new_v4()));
        fs::create_dir_all(directory.join("backups")).unwrap();
        for schema in 1..=5 {
            let name = format!("before-v{schema}-{}.db", Uuid::new_v4());
            fs::write(directory.join("backups").join(name), schema.to_string()).unwrap();
        }
        directory
    }

    /// The schema in the name of every backup, in order.
    fn schemas(directory: &Path) -> Vec<u32> {
        let mut schemas = fs::read_dir(directory.join("backups"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter_map(|name| {
                name.strip_prefix("before-v")?
                    .split_once('-')?
                    .0
                    .parse()
                    .ok()
            })
            .collect::<Vec<_>>();
        schemas.sort_unstable();
        schemas
    }

    /// Opens the engine's state, waits for the removal, and says whether it ended well: a job that
    /// failed is not accepted again at once.
    fn start(directory: &Path) -> bool {
        let mut core = Core::open(directory).unwrap();
        let limit = Instant::now() + Duration::from_secs(30);
        while core.background.is_active(JOB) {
            assert!(Instant::now() < limit, "the removal ends");
            core.apply_background();
            std::thread::sleep(Duration::from_millis(1));
        }
        core.background.accepts(JOB)
    }

    #[test]
    fn a_start_keeps_the_two_newest_backups_and_every_other_file() {
        let directory = profile_with_five_backups();
        let folder = directory.join("backups");
        let id = Uuid::new_v4();
        let others = [
            "notes.txt".to_owned(),
            format!("before-v1-{id}.db.old"),
            format!("copy of before-v1-{id}.db"),
            "before-v1-monday.db".to_owned(),
        ];
        for name in &others {
            fs::write(folder.join(name), "mine").unwrap();
        }
        let a_folder = folder.join(format!("before-v1-{id}.db"));
        fs::create_dir(&a_folder).unwrap();
        fs::write(a_folder.join("inside"), "mine").unwrap();
        #[cfg(unix)]
        let link = {
            let link = folder.join(format!("before-v2-{id}.db"));
            soyeht_platform::fs::symlink(folder.join(&others[0]), &link).unwrap();
            link
        };

        assert!(start(&directory));

        for name in &others {
            assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), "mine");
        }
        assert_eq!(fs::read_to_string(a_folder.join("inside")).unwrap(), "mine");
        fs::remove_dir_all(a_folder).unwrap();
        #[cfg(unix)]
        fs::remove_file(link).unwrap();
        for name in &others {
            fs::remove_file(folder.join(name)).unwrap();
        }
        assert_eq!(schemas(&directory), [4, 5]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_backup_of_the_migration_that_just_ended_is_one_of_the_two() {
        let directory = profile_with_five_backups();
        // A database from before the first migration.
        fs::write(directory.join("soyeht.db"), "").unwrap();
        assert!(start(&directory));
        assert_eq!(
            schemas(&directory),
            [5, soyeht_store::database::SCHEMA_VERSION]
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_start_that_fails_removes_no_backup() {
        let directory = profile_with_five_backups();
        fs::write(
            directory.join("soyeht.db"),
            "this is not a database, and long enough",
        )
        .unwrap();
        assert!(Core::open(&directory).is_err());
        assert_eq!(schemas(&directory), [1, 2, 3, 4, 5]);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Unix lets a file go only from a folder that can be written.
    #[cfg(unix)]
    #[test]
    fn a_removal_that_fails_is_reported_and_the_next_start_tries_again() {
        use std::os::unix::fs::PermissionsExt;
        let directory = profile_with_five_backups();
        let folder = directory.join("backups");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
        let ended_well = start(&directory);
        // Before the checks, so a test that fails leaves a folder that can be removed.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        if schemas(&directory) == [4, 5] {
            // Root removes a file whatever the mode of its folder says.
            return fs::remove_dir_all(directory).unwrap();
        }
        assert!(!ended_well);
        assert_eq!(schemas(&directory), [1, 2, 3, 4, 5]);
        assert!(start(&directory));
        assert_eq!(schemas(&directory), [4, 5]);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Holds the job at its disk work until the test lets it go.
    struct SlowDisk(Mutex<mpsc::Receiver<()>>);

    impl Hooks for SlowDisk {
        fn before_disk_work(&self, method: &str) {
            if method == JOB {
                self.0.lock().unwrap().recv().unwrap();
            }
        }
    }

    #[test]
    fn the_start_does_not_wait_for_the_disk() {
        let directory = profile_with_five_backups();
        let (release, held) = mpsc::channel();
        let hooks = Arc::new(SlowDisk(Mutex::new(held)));
        let mut core = Core::open_with(&directory, hooks).unwrap();
        // The engine is open and does its work while the removal has not touched a file.
        core.apply_background();
        assert!(core.background.is_active(JOB));
        assert_eq!(schemas(&directory), [1, 2, 3, 4, 5]);
        release.send(()).unwrap();
        let limit = Instant::now() + Duration::from_secs(30);
        while schemas(&directory) != [4, 5] {
            assert!(Instant::now() < limit, "the removal goes on");
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(core);
        fs::remove_dir_all(directory).unwrap();
    }
}
