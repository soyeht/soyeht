//! Narrow database controls used by cross-crate integration tests.
//!
//! This feature keeps driver access and query text inside the persistence
//! crate while letting process-level tests inspect durable boundaries.

use crate::{
    database::{Error, Result},
    segments::{Log, SharedRecord},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

thread_local! {
    static STATEMENTS: Cell<u64> = const { Cell::new(0) };
    static THREAD_COMMITS: Cell<u64> = const { Cell::new(0) };
    static REFUSES_COMMITS: Cell<bool> = const { Cell::new(false) };
    static REFUSED_COMMITS: Cell<u64> = const { Cell::new(0) };
    static FLUSHED: RefCell<Option<Vec<PathBuf>>> = const { RefCell::new(None) };
}

/// Notes a segment file or directory that reached the disk, when this thread asked for it.
pub(crate) fn segment_flushed(path: &Path) {
    FLUSHED.with_borrow_mut(|flushed| {
        if let Some(flushed) = flushed {
            flushed.push(path.to_owned());
        }
    });
}

/// The segment files and directories flushed on this thread since the previous call, oldest
/// first. The first call only starts the record. A test asserts what was flushed with it, since
/// how long a flush takes is the machine's.
pub fn take_flushed() -> Vec<PathBuf> {
    FLUSHED.replace(Some(Vec::new())).unwrap_or_default()
}

/// Writes `record` to the log without flushing it, as the engine's writer does off its lock.
pub fn append_unsynced(log: &mut Log, record: SharedRecord) -> Result<()> {
    let append = log.prepare(vec![record])?;
    append.write()?;
    log.commit(&append)
}

/// Counts a statement the engine's connection starts, per thread, so a test can assert that a
/// code path runs no SQL.
pub(crate) fn statement_started() {
    STATEMENTS.with(|count| count.set(count.get() + 1));
}

static COMMITS: AtomicU64 = AtomicU64::new(0);

/// Counts a commit of any connection a store opened, in a transaction or not.
pub(crate) fn commit_made() {
    COMMITS.fetch_add(1, Ordering::Relaxed);
    THREAD_COMMITS.with(|count| count.set(count.get() + 1));
}

/// Refuses every commit this thread makes, in a transaction or outside one, until it is dropped.
/// The transaction is rolled back and its caller gets SQLite's error, as when the disk is full.
#[must_use]
pub struct RefusedCommits(());

pub fn refuse_commits() -> RefusedCommits {
    REFUSES_COMMITS.set(true);
    REFUSED_COMMITS.set(0);
    RefusedCommits(())
}

impl RefusedCommits {
    /// How many commits were refused so far, for a test that has to know its commit was reached.
    pub fn count(&self) -> u64 {
        REFUSED_COMMITS.get()
    }
}

impl Drop for RefusedCommits {
    fn drop(&mut self) {
        REFUSES_COMMITS.set(false);
    }
}

/// Whether the commit being made is refused, which counts it.
pub(crate) fn refuses_commit() -> bool {
    let refused = REFUSES_COMMITS.get();
    if refused {
        REFUSED_COMMITS.set(REFUSED_COMMITS.get() + 1);
    }
    refused
}

/// Commits made by every store of this process since it began, for a test that counts the
/// durable writes of a code path.
pub fn commits_made() -> u64 {
    COMMITS.load(Ordering::Relaxed)
}

/// Commits made on this thread since it began: what `commits_made` counts, without the commits of
/// the tests that run beside this one.
pub fn commits_made_here() -> u64 {
    THREAD_COMMITS.with(Cell::get)
}

/// Statements started by stores opened on this thread, since the thread began.
pub fn statements_started() -> u64 {
    STATEMENTS.with(Cell::get)
}

pub struct DatabaseProbe {
    connection: Connection,
}

impl DatabaseProbe {
    pub fn open(directory: &Path) -> Result<Self> {
        let connection = Connection::open(directory.join("soyeht.db"))?;
        connection.busy_timeout(Duration::from_secs(5))?;
        Ok(Self { connection })
    }

    /// How many pages the write-ahead log has.
    pub fn log_pages(&self) -> Result<i64> {
        Ok(crate::checkpoint::log_pages(&self.connection)?.0)
    }

    /// Keeps the log from starting again while this probe lives, so that it only grows.
    pub fn keep_log(&self) -> Result<()> {
        let read = "BEGIN; SELECT count(*) FROM events";
        Ok(self.connection.execute_batch(read)?)
    }

    /// Makes the store refuse to write a move, or lets it again.
    pub fn refuse_move_writes(&self, refuse: bool) -> Result<()> {
        self.refuse_inserts("refuse_moves", "moves", "1", refuse)
    }

    /// Makes the store refuse the idempotency receipt of a client's request, or lets it again.
    /// The receipts of the engine's own writes are still taken.
    pub fn refuse_client_receipts(&self, refuse: bool) -> Result<()> {
        let of_a_client = "NEW.scope NOT LIKE 'engine-%'";
        self.refuse_inserts("refuse_receipts", "idempotency", of_a_client, refuse)
    }

    fn refuse_inserts(&self, trigger: &str, table: &str, when: &str, refuse: bool) -> Result<()> {
        let statement = if refuse {
            format!(
                "CREATE TRIGGER {trigger} BEFORE INSERT ON {table} WHEN {when} \
                 BEGIN SELECT RAISE(ABORT, 'refused by a test'); END"
            )
        } else {
            format!("DROP TRIGGER {trigger}")
        };
        self.connection.execute_batch(&statement)?;
        Ok(())
    }

    pub fn age_agent(&self, pane_id: &str, cancel: bool) -> Result<()> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM agent_runtime WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let mut state: Value = serde_json::from_str(&raw)?;
        state["last_update_ms"] = Value::from(0);
        if state["active_silent_since_ms"].is_i64() {
            state["active_silent_since_ms"] = Value::from(0);
        }
        let pending = state["client"]["pending"]
            .as_object_mut()
            .ok_or(Error::TestFixture("test runtime has no pending calls"))?;
        for call in pending.values_mut() {
            call["sent_at_ms"] = Value::from(0);
        }
        if cancel {
            if !state["cancel_at_ms"].is_i64() {
                return Err(Error::TestFixture("test runtime has no cancellation"));
            }
            state["cancel_at_ms"] = Value::from(0);
        }
        self.connection.execute(
            "UPDATE agent_runtime SET payload=?1 WHERE pane_id=?2",
            params![state.to_string(), pane_id],
        )?;
        Ok(())
    }

    pub fn set_agent_silent_since(&self, pane_id: &str, value: i64) -> Result<()> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM agent_runtime WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let mut state: Value = serde_json::from_str(&raw)?;
        if !state["active_silent_since_ms"].is_i64() {
            return Err(Error::TestFixture("test agent has no silent prompt"));
        }
        state["active_silent_since_ms"] = Value::from(value);
        self.connection.execute(
            "UPDATE agent_runtime SET payload=?1 WHERE pane_id=?2",
            params![state.to_string(), pane_id],
        )?;
        Ok(())
    }

    pub fn set_experiment_capture(&self, pane_id: &str, on: bool) -> Result<()> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM panes WHERE id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let mut pane: Value = serde_json::from_str(&raw)?;
        pane["experimentCapture"] = serde_json::json!({"on": on});
        self.connection.execute(
            "UPDATE panes SET payload=?1 WHERE id=?2",
            params![pane.to_string(), pane_id],
        )?;
        Ok(())
    }

    pub fn install_terminal_harness_session(
        &self,
        pane_id: &str,
        command: &Path,
        capability: &str,
    ) -> Result<u32> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM panes WHERE id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let instance_key = format!("managed-terminal-{capability}");
        let mut pane: Value = serde_json::from_str(&raw)?;
        let generation = pane["generation"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or(Error::TestFixture("test terminal has no generation"))?;
        let cwd = pane["cwd"]
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::TestFixture("test terminal has no directory"))?;
        let cols = pane["cols"]
            .as_u64()
            .ok_or(Error::TestFixture("test terminal has no columns"))?;
        let rows = pane["rows"]
            .as_u64()
            .ok_or(Error::TestFixture("test terminal has no rows"))?;
        pane["pid"] = Value::Null;
        pane["state"] = Value::from("starting");
        pane["phrase"] = Value::from("Starting terminal harness");
        pane["experimentCapture"] = serde_json::json!({"on": true});
        let launch = serde_json::json!({
            "launchType":"terminal_harness",
            "spawn":{
                "instance_key":instance_key,
                "generation":generation,
                "kind":"pty",
                "cwd":cwd,
                "argv":[command,"--settings","{}"],
                "env":{},
                "cols":cols,
                "rows":rows
            },
            "harness":{"identity":"known","id":"registry.claude-acp","version":null},
            "hookBinding":capability
        });
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "UPDATE panes SET payload=?1,instance_key=?2,instance_id=NULL,supervisor_id=NULL WHERE id=?3",
            params![pane.to_string(), instance_key, pane_id],
        )?;
        transaction.execute(
            "INSERT INTO pane_launches(pane_id,payload) VALUES (?1,?2) ON CONFLICT(pane_id) DO UPDATE SET payload=excluded.payload",
            params![pane_id, launch.to_string()],
        )?;
        transaction.commit()?;
        Ok(generation)
    }

    /// Gives the terminal harness session of `pane_id` the session id Soyeht chose for the harness
    /// (`--session-id`), by which the harness names its record.
    pub fn set_terminal_harness_record_session(
        &self,
        pane_id: &str,
        session_id: &str,
    ) -> Result<()> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM pane_launches WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let mut launch: Value = serde_json::from_str(&raw)?;
        launch["sessionId"] = Value::from(session_id);
        self.connection.execute(
            "UPDATE pane_launches SET payload=?1 WHERE pane_id=?2",
            params![launch.to_string(), pane_id],
        )?;
        Ok(())
    }

    pub fn agent_outbox_empty(&self, pane_id: &str) -> Result<bool> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM agent_outbox WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        Ok(count == 0)
    }

    pub fn agent_silence(&self, pane_id: &str) -> Result<(bool, Option<i64>)> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM agent_runtime WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let state: Value = serde_json::from_str(&raw)?;
        Ok((
            state["active_output_observed"].as_bool().unwrap_or(true),
            state["active_silent_since_ms"].as_i64(),
        ))
    }

    /// Makes the database refuse every new version of a file, or take them again.
    pub fn refuse_file_versions(&self, refuse: bool) -> Result<()> {
        self.connection.execute_batch(if refuse {
            "CREATE TRIGGER refuse_file_versions BEFORE INSERT ON editor_file_versions \
             BEGIN SELECT RAISE(ABORT, 'refused by a test'); END;"
        } else {
            "DROP TRIGGER refuse_file_versions;"
        })?;
        Ok(())
    }

    pub fn editor_draft(&self, file_id: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT draft_text FROM editor_files WHERE file_id=?1",
                [file_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    pub fn make_task_retry_due(&self, workspace_id: &str, task_id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE task_block_retries SET due_ms=0 WHERE workspace_id=?1 AND task_id=?2",
            params![workspace_id, task_id],
        )?;
        if changed != 1 {
            return Err(Error::TestFixture("test task has no scheduled retry"));
        }
        Ok(())
    }

    pub fn agent_binding(&self, pane_id: &str) -> Result<String> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM agent_runtime WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let state: Value = serde_json::from_str(&raw)?;
        state["binding"]
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::TestFixture("test runtime has no agent binding"))
    }

    pub fn remove_agent_binding(&self, pane_id: &str) -> Result<()> {
        let raw: String = self.connection.query_row(
            "SELECT payload FROM agent_runtime WHERE pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        let mut state: Value = serde_json::from_str(&raw)?;
        state
            .as_object_mut()
            .ok_or(Error::TestFixture("test runtime is not an object"))?
            .remove("binding")
            .ok_or(Error::TestFixture("test runtime has no agent binding"))?;
        self.connection.execute(
            "UPDATE agent_runtime SET payload=?1 WHERE pane_id=?2",
            params![state.to_string(), pane_id],
        )?;
        Ok(())
    }

    pub fn event_count(&self, method: &str) -> Result<u64> {
        let count: i64 = self.connection.query_row(
            "SELECT count(*) FROM events WHERE method=?1",
            [method],
            |row| row.get(0),
        )?;
        u64::try_from(count).map_err(|_| Error::TestFixture("negative test event count"))
    }

    pub fn event_count_by_field(&self, method: &str, field: &str, value: &str) -> Result<u64> {
        let path = format!("$.{field}");
        let count: i64 = self.connection.query_row(
            "SELECT count(*) FROM events WHERE method=?1 AND json_extract(params,?2)=?3",
            params![method, path, value],
            |row| row.get(0),
        )?;
        u64::try_from(count).map_err(|_| Error::TestFixture("negative test event count"))
    }

    pub fn latest_event(&self, method: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self
            .connection
            .query_row(
                "SELECT params FROM events WHERE method=?1 ORDER BY id DESC LIMIT 1",
                [method],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|value| Ok(serde_json::from_str(&value)?))
            .transpose()
    }

    pub fn request_result(&self, method: &str, pane_id: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self
            .connection
            .query_row(
                "SELECT result FROM agent_requests WHERE method=?1 AND pane_id=?2",
                params![method, pane_id],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|value| Ok(serde_json::from_str(&value)?))
            .transpose()
    }

    pub fn latest_request_result(&self, method: &str, pane_id: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self
            .connection
            .query_row(
                "SELECT result FROM agent_requests WHERE method=?1 AND pane_id=?2 ORDER BY source_seq DESC LIMIT 1",
                params![method, pane_id],
                |row| row.get(0),
            )
            .optional()?;
        raw.map(|value| Ok(serde_json::from_str(&value)?))
            .transpose()
    }

    pub fn open_request_count(&self, pane_id: &str) -> Result<u64> {
        let count: i64 = self.connection.query_row(
            "SELECT count(*) FROM agent_requests WHERE result IS NULL AND pane_id=?1",
            [pane_id],
            |row| row.get(0),
        )?;
        u64::try_from(count).map_err(|_| Error::TestFixture("negative test request count"))
    }

    pub fn request_count(&self, method: &str) -> Result<u64> {
        let count: i64 = self.connection.query_row(
            "SELECT count(*) FROM agent_requests WHERE method=?1",
            [method],
            |row| row.get(0),
        )?;
        u64::try_from(count).map_err(|_| Error::TestFixture("negative test request count"))
    }

    /// Makes the database one of the next version of Soyeht, and says which schema that is.
    pub fn raise_schema(&self) -> Result<u32> {
        let next = crate::database::SCHEMA_VERSION + 1;
        self.connection.pragma_update(None, "user_version", next)?;
        Ok(next)
    }

    pub fn engine_generation(&self) -> Result<u64> {
        let value: String = self.connection.query_row(
            "SELECT value FROM metadata WHERE key='engine_generation'",
            [],
            |row| row.get(0),
        )?;
        value
            .parse()
            .map_err(|_| Error::TestFixture("invalid test engine generation"))
    }

    pub fn expire_request(&self, request_id: &str) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE agent_requests SET expires_ms=0 WHERE request_id=?1",
            [request_id],
        )?;
        if changed != 1 {
            return Err(Error::TestFixture("test request not found"));
        }
        Ok(())
    }
}
