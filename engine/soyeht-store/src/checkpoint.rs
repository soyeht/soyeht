//! The checkpoint of the write-ahead log: SQLite copies what was committed from the log into the
//! database file and flushes both, which takes as long as the disk does. It runs on a connection of
//! its own, so whoever runs it needs no hold of the store, and commits go on meanwhile.
//!
//! It adds nothing to durability: a commit is flushed to the log before it returns
//! (`synchronous=FULL`). A checkpoint only lets the log start again from its beginning.

use crate::{Result, database::Store};
use rusqlite::{Connection, OpenFlags};
use soyeht_platform::hold_cost::{Cost, commit_made, timed};
use std::path::PathBuf;

/// How long the log may grow before SQLite checkpoints it inside the commit that made it so long, in
/// pages. It is what bounds the log when a [`Checkpoint`] fails or does not come in time.
const AUTOCHECKPOINT_PAGES: i32 = 1000;

/// How long the log may be before a [`Checkpoint`] is due, in pages: far enough below
/// [`AUTOCHECKPOINT_PAGES`] that it usually ends before a commit has to do the same.
const DUE_PAGES: i64 = AUTOCHECKPOINT_PAGES as i64 / 4;

/// One checkpoint to run, off any lock that guards the store.
pub struct Checkpoint {
    database: PathBuf,
}

/// Counts each commit of `connection` for the hold of the Core lock that made it, and makes the
/// commits do the checkpoint of a long log. That is what SQLite's own `wal_autocheckpoint` does, and
/// its time is charged to the hold.
pub(crate) fn watch_commits(connection: &Connection) {
    connection.wal_hook(Some(|log, pages| {
        commit_made();
        if pages >= AUTOCHECKPOINT_PAGES {
            // ignored: the commit is done and safe. A checkpoint that runs elsewhere makes this one
            // refuse, and what a disk refuses here the next one meets again.
            let _ = timed(Cost::Checkpoint, || log.checkpoint());
        }
        Ok(())
    }));
}

/// The pages in the log, and how many of them a checkpoint has copied. Reads no file.
pub(crate) fn log_pages(connection: &Connection) -> Result<(i64, i64)> {
    // NOOP checkpoints nothing; it only answers. An SQLite before 3.51 does not know the word and
    // makes a PASSIVE checkpoint of it: the one built in is newer.
    let pages = connection.query_row("PRAGMA wal_checkpoint=NOOP", [], |row| {
        Ok((row.get(1)?, row.get(2)?))
    })?;
    Ok(pages)
}

impl Store {
    /// Whether the log has grown enough for a [`Checkpoint`] before its time. The answer changes
    /// only with a commit, so it is looked at once for each state of the store.
    pub fn checkpoint_due(&self) -> Result<bool> {
        let changes = self.change_counter();
        if self.log_seen.replace(changes) == changes {
            return Ok(false);
        }
        let (written, copied) = log_pages(&self.connection)?;
        Ok(written >= DUE_PAGES && written > copied)
    }

    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            database: self.path.clone(),
        }
    }
}

impl Checkpoint {
    /// Copies what it can without waiting for a reader or a writer; the rest is for the next one.
    pub fn run(&self) -> Result<()> {
        // Never makes the file: the profile may be gone by now.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(&self.database, flags)?;
        // FULL flushes the log before the database file is written, and that file before the log
        // may start again.
        connection.execute_batch("PRAGMA synchronous=FULL; PRAGMA wal_checkpoint(PASSIVE)")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Transaction, TransactionBehavior};
    use serde_json::json;
    use std::{fs, path::Path};

    /// What each commit of these tests writes, at least.
    const COMMIT_BYTES: usize = 64 * 1024;

    fn store() -> (Store, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("soyeht-checkpoint-{}", uuid::Uuid::new_v4()));
        (Store::open(&directory).unwrap(), directory)
    }

    fn commit(store: &mut Store, count: usize) {
        for _ in 0..count {
            let key = uuid::Uuid::new_v4().to_string();
            let event = json!({"text":"x".repeat(COMMIT_BYTES)});
            store
                .mutate("system", &key, "event", |_| {
                    Ok((json!({}), vec![("engine.restarted".into(), event)]))
                })
                .unwrap();
        }
    }

    fn log_bytes(directory: &Path) -> u64 {
        fs::metadata(directory.join("soyeht.db-wal")).unwrap().len()
    }

    /// The longest log that the checkpoint inside a commit allows, with room for that commit.
    fn bound(store: &Store) -> u64 {
        let page: u32 = store
            .connection()
            .pragma_query_value(None, "page_size", |row| row.get(0))
            .unwrap();
        u64::from(AUTOCHECKPOINT_PAGES.unsigned_abs()) * u64::from(page) * 3 / 2
    }

    #[test]
    fn a_checkpoint_lets_the_log_start_again_while_the_store_is_in_use() {
        let (mut store, directory) = store();
        commit(&mut store, 8);
        let grown = log_bytes(&directory);
        for _ in 0..20 {
            // The store's connection has a transaction open, as when a request holds it.
            let held =
                Transaction::new_unchecked(store.connection(), TransactionBehavior::Immediate)
                    .unwrap();
            let checkpoint = store.checkpoint();
            std::thread::spawn(move || checkpoint.run())
                .join()
                .unwrap()
                .unwrap();
            drop(held);
            commit(&mut store, 4);
        }
        assert_eq!(log_bytes(&directory), grown, "the log was used again");
        drop(store);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_checkpoint_is_due_when_the_log_is_long_and_not_when_it_was_copied() {
        let (mut store, directory) = store();
        store.checkpoint().run().unwrap();
        commit(&mut store, 1);
        assert!(!store.checkpoint_due().unwrap(), "a short log waits");
        while log_pages(&store.connection).unwrap().0 < DUE_PAGES {
            commit(&mut store, 1);
        }
        assert!(store.checkpoint_due().unwrap());
        assert!(
            !store.checkpoint_due().unwrap(),
            "nothing was written since"
        );
        store.checkpoint().run().unwrap();
        commit(&mut store, 1);
        assert!(!store.checkpoint_due().unwrap(), "the log started again");
        drop(store);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_log_stays_bounded_when_no_checkpoint_of_its_own_ever_runs() {
        let (mut store, directory) = store();
        let bound = bound(&store);
        let commits = usize::try_from(bound).unwrap() * 4 / COMMIT_BYTES;
        soyeht_platform::hold_cost::start();
        for _ in 0..commits {
            commit(&mut store, 1);
            assert!(log_bytes(&directory) <= bound);
        }
        let costs = soyeht_platform::hold_cost::finish();
        assert!(!costs.checkpoint.is_zero(), "a slow commit says so");
        drop(store);
        fs::remove_dir_all(directory).unwrap();
    }

    /// While a checkpoint runs, the one inside a commit does nothing, so the log grows for as long
    /// as the disk takes. A reader keeps the log from starting again in the same way, and can be held
    /// here.
    #[test]
    fn a_log_that_grew_while_it_could_not_start_again_stops_growing_after() {
        let (mut store, directory) = store();
        let bound = bound(&store);
        let commits = usize::try_from(bound).unwrap() * 2 / COMMIT_BYTES;
        commit(&mut store, 1);
        let reader = Connection::open(directory.join("soyeht.db")).unwrap();
        reader
            .execute_batch("BEGIN; SELECT count(*) FROM events")
            .unwrap();
        commit(&mut store, commits);
        assert!(log_bytes(&directory) > bound);
        reader.execute_batch("COMMIT").unwrap();

        commit(&mut store, 1);
        let grown = log_bytes(&directory);
        commit(&mut store, commits);
        assert_eq!(log_bytes(&directory), grown);
        drop((reader, store));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_checkpoint_of_a_profile_that_is_gone_fails_and_makes_nothing() {
        let (store, directory) = store();
        let checkpoint = store.checkpoint();
        drop(store);
        fs::remove_dir_all(&directory).unwrap();
        assert!(checkpoint.run().is_err());
        assert!(!directory.exists());
    }
}
