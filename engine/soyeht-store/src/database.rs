use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soyeht_platform::fs::{rename_no_replace, set_private_dir, set_private_file, sync_directory};
use soyeht_protocol::ErrorKind;
use std::{
    cell::Cell,
    fmt, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

mod migrations;

pub const SCHEMA_VERSION: u32 = 45;
/// What the operation key of a message of `pane.view.say` starts with. The engine's orphan sweep
/// leaves its intent for [`Store::prune`]: a message is never typed a second time while its key is
/// remembered.
pub const MESSAGE_OPERATION: &str = "say-";

#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    DiskFull,
    Json(serde_json::Error),
    Io(io::Error),
    FutureVersion(u32),
    IdempotencyConflict,
    CursorTooOld,
    DatabasePathIsSymlink,
    InvalidEngineGeneration,
    InvalidIdempotencyKey,
    EventParametersNotObject,
    CursorAhead,
    NegativeEventId,
    NegativeEventCursor,
    PairingRequestLimit,
    ApprovedPairTokenMissing,
    InvalidQueuedPrompt,
    PromptQueueFull,
    AttentionItemTooLarge,
    AttentionPaneMismatch,
    AgentRuntimeTooLarge,
    StaleAgentGeneration,
    NewOutboxHasProgress,
    IncompleteOutboxRecord,
    InvalidOutboxEnvelope,
    AgentOutboxFull,
    InvalidPartialWriteReceipt,
    NativeWriteAttemptsExhausted,
    NativeMessageIncomplete,
    InvalidNativeRequestIdentity,
    PublicRequestTooLarge,
    PendingRequestsTooLarge,
    NativeRequestNotFound,
    NativeEffectNotFound,
    NativeEffectNotPending,
    NativeEffectAlreadyStarted,
    InvalidTranscriptSequence,
    TranscriptMessageTooLarge,
    TranscriptMutation,
    StaleTranscriptReplay,
    InvalidTranscriptPageLimit,
    TranscriptPageTooLarge,
    InvalidSegmentEntry,
    InvalidSegmentHeader,
    SegmentHole,
    InvalidTerminalRecord,
    SegmentIndexMissing,
    SegmentWriteUnderLock,
    SegmentsNotWritable,
    CursorOutOfRange,
    TerminalRecordTooLarge,
    MalformedRecordOffset,
    MalformedRecordLength,
    InvalidRecordLayout,
    TerminalOffsetOverflow,
    SegmentChecksumMismatch,
    MalformedGap,
    InvalidRecordInterval,
    InvalidTaskLimit,
    InvalidTaskNumber,
    InvalidTaskVersion,
    TaskVersionConflict,
    TaskDependencyCycle,
    SubitemNotFound,
    AttemptNotFound,
    TaskReservationConflict,
    InvalidReviewVersion,
    ReviewVersionConflict,
    InvalidUsageReading,
    InvalidEditorFile,
    InvalidFileHistoryLimit,
    FileVersionNotFound,
    InvalidFileReplacement,
    FileReplacementBusy,
    FileReplacementIncomplete,
    InvalidLanguageServerCheckpoint,
    InvalidEditorAgentReview,
    InvalidWebSessionGrant,
    InvalidWebPermission,
    InvalidWritingDocument,
    InvalidWritingSidecar,
    InvalidWritingCreateIntent,
    InvalidAgentModelRefusal,
    InvalidHarnessSignIn,
    InvalidAdapterAcknowledgement,
    InvalidProjectTrust,
    InvalidMove,
    InvalidTerminalMessage,
    InvalidAvatar,
    AvatarInUse,
    StaleAvatarBinding,
    TestFixture(&'static str),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(e) => write!(f, "database: {e}"),
            Self::DiskFull => f.write_str("storage is full"),
            Self::Json(e) => write!(f, "JSON: {e}"),
            Self::Io(e) => write!(f, "storage: {e}"),
            Self::FutureVersion(v) => write!(f, "database schema {v} is newer than this engine"),
            Self::IdempotencyConflict => f.write_str("idempotency conflict"),
            Self::CursorTooOld => f.write_str("cursor too old"),
            Self::DatabasePathIsSymlink => f.write_str("database path is a symlink"),
            Self::InvalidEngineGeneration => f.write_str("invalid engine generation"),
            Self::InvalidIdempotencyKey => f.write_str("invalid idempotency scope or key"),
            Self::EventParametersNotObject => f.write_str("event parameters must be an object"),
            Self::CursorAhead => f.write_str("cursor is ahead of engine"),
            Self::NegativeEventId => f.write_str("negative event id"),
            Self::NegativeEventCursor => f.write_str("negative event cursor"),
            Self::PairingRequestLimit => f.write_str("pairing request limit reached"),
            Self::ApprovedPairTokenMissing => f.write_str("approved pair request has no token"),
            Self::InvalidQueuedPrompt => f.write_str("invalid queued prompt"),
            Self::PromptQueueFull => f.write_str("prompt queue is full"),
            Self::AttentionItemTooLarge => f.write_str("attention item exceeds its limit"),
            Self::AttentionPaneMismatch => {
                f.write_str("attention pane belongs to another workspace")
            }
            Self::AgentRuntimeTooLarge => f.write_str("agent runtime exceeds its limit"),
            Self::StaleAgentGeneration => f.write_str("stale agent generation"),
            Self::NewOutboxHasProgress => f.write_str("new outbox operation has delivery progress"),
            Self::IncompleteOutboxRecord => f.write_str("outbox needs one complete ACP line"),
            Self::InvalidOutboxEnvelope => f.write_str("outbox needs a JSON-RPC envelope"),
            Self::AgentOutboxFull => f.write_str("agent outbox is full"),
            Self::InvalidPartialWriteReceipt => f.write_str("invalid native partial-write receipt"),
            Self::NativeWriteAttemptsExhausted => f.write_str("native write attempts exhausted"),
            Self::NativeMessageIncomplete => f.write_str("native message is not fully delivered"),
            Self::InvalidNativeRequestIdentity => f.write_str("invalid native request identity"),
            Self::PublicRequestTooLarge => {
                f.write_str("public request exceeds the snapshot item limit")
            }
            Self::PendingRequestsTooLarge => {
                f.write_str("pending native requests exceed their limit")
            }
            Self::NativeRequestNotFound => f.write_str("native request not found"),
            Self::NativeEffectNotFound => f.write_str("native effect not found"),
            Self::NativeEffectNotPending => f.write_str("request is not a pending native effect"),
            Self::NativeEffectAlreadyStarted => f.write_str("native effect already started"),
            Self::InvalidTranscriptSequence => f.write_str("invalid transcript sequence"),
            Self::TranscriptMessageTooLarge => {
                f.write_str("transcript message exceeds its byte limit")
            }
            Self::TranscriptMutation => {
                f.write_str("transcript identity or completed content changed")
            }
            Self::StaleTranscriptReplay => f.write_str("replay belongs to a previous generation"),
            Self::InvalidTranscriptPageLimit => f.write_str("invalid transcript page limit"),
            Self::TranscriptPageTooLarge => f.write_str("transcript message exceeds page bounds"),
            Self::InvalidSegmentEntry => f.write_str("invalid segment filename or type"),
            Self::InvalidSegmentHeader => f.write_str("invalid segment header or size"),
            Self::SegmentHole => f.write_str("unmarked hole in terminal segments"),
            Self::InvalidTerminalRecord => f.write_str("noncontiguous or empty terminal record"),
            Self::SegmentIndexMissing => f.write_str("terminal segment was not created"),
            Self::SegmentWriteUnderLock => {
                f.write_str("terminal segment written while a lock is held")
            }
            Self::SegmentsNotWritable => f.write_str("the terminal segments take no write"),
            Self::CursorOutOfRange => f.write_str("terminal cursor outside retained range"),
            Self::TerminalRecordTooLarge => f.write_str("terminal record too large"),
            Self::MalformedRecordOffset => f.write_str("terminal record offset is malformed"),
            Self::MalformedRecordLength => f.write_str("terminal record length is malformed"),
            Self::InvalidRecordLayout => f.write_str("invalid terminal record length or type"),
            Self::TerminalOffsetOverflow => f.write_str("terminal offset overflow"),
            Self::SegmentChecksumMismatch => f.write_str("terminal record checksum mismatch"),
            Self::MalformedGap => f.write_str("terminal gap length is malformed"),
            Self::InvalidRecordInterval => f.write_str("invalid terminal record interval"),
            Self::InvalidTaskLimit => f.write_str("invalid task page limit"),
            Self::InvalidTaskNumber => f.write_str("invalid task number"),
            Self::InvalidTaskVersion => f.write_str("invalid task version"),
            Self::TaskVersionConflict => f.write_str("task version conflict"),
            Self::TaskDependencyCycle => f.write_str("task dependency cycle"),
            Self::SubitemNotFound => f.write_str("task subitem not found"),
            Self::AttemptNotFound => f.write_str("task attempt not found"),
            Self::TaskReservationConflict => f.write_str("task reservation conflict"),
            Self::InvalidReviewVersion => f.write_str("invalid task review version"),
            Self::ReviewVersionConflict => f.write_str("task review version conflict"),
            Self::InvalidUsageReading => f.write_str("invalid stored usage reading"),
            Self::InvalidEditorFile => f.write_str("invalid stored editor file"),
            Self::InvalidFileHistoryLimit => f.write_str("invalid file history page limit"),
            Self::FileVersionNotFound => f.write_str("file version not found"),
            Self::InvalidFileReplacement => f.write_str("invalid file replacement"),
            Self::FileReplacementBusy => f.write_str("workspace already has a file replacement"),
            Self::FileReplacementIncomplete => f.write_str("file replacement is incomplete"),
            Self::InvalidLanguageServerCheckpoint => {
                f.write_str("invalid language server checkpoint")
            }
            Self::InvalidEditorAgentReview => f.write_str("invalid editor agent review"),
            Self::InvalidWebSessionGrant => f.write_str("invalid web session grant"),
            Self::InvalidWebPermission => f.write_str("invalid web permission request"),
            Self::InvalidWritingDocument => f.write_str("invalid writing document"),
            Self::InvalidWritingSidecar => f.write_str("invalid writing sidecar"),
            Self::InvalidWritingCreateIntent => f.write_str("invalid writing create intent"),
            Self::InvalidAgentModelRefusal => f.write_str("invalid agent model refusal"),
            Self::InvalidHarnessSignIn => f.write_str("invalid harness sign-in"),
            Self::InvalidAdapterAcknowledgement => f.write_str("invalid adapter acknowledgement"),
            Self::InvalidProjectTrust => f.write_str("invalid project trust"),
            Self::InvalidMove => f.write_str("invalid move"),
            Self::InvalidTerminalMessage => f.write_str("invalid terminal message"),
            Self::InvalidAvatar => f.write_str("invalid avatar"),
            Self::AvatarInUse => f.write_str("an open workspace has this avatar"),
            Self::StaleAvatarBinding => f.write_str("the avatar binding changed since it was read"),
            Self::TestFixture(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for Error {}

/// The protocol kind the engine presents for a storage failure. The mapping lives beside the
/// failures it names, so a new one cannot be added without deciding what a client sees.
impl From<&Error> for ErrorKind {
    fn from(error: &Error) -> Self {
        match error {
            Error::IdempotencyConflict => ErrorKind::IdempotencyConflict,
            Error::CursorTooOld => ErrorKind::CursorTooOld,
            Error::DiskFull => ErrorKind::DiskFull,
            Error::TaskVersionConflict | Error::StaleAvatarBinding => ErrorKind::StaleVersion,
            Error::AvatarInUse => ErrorKind::PaneBusy,
            Error::TaskDependencyCycle => ErrorKind::DependencyCycle,
            Error::TaskReservationConflict => ErrorKind::TaskHasOwner,
            Error::SubitemNotFound => ErrorKind::NotFound,
            Error::FileVersionNotFound => ErrorKind::NotFound,
            Error::FileReplacementBusy => ErrorKind::StaleVersion,
            Error::InvalidEngineGeneration
            | Error::InvalidIdempotencyKey
            | Error::EventParametersNotObject
            | Error::CursorAhead
            | Error::NegativeEventId
            | Error::NegativeEventCursor
            | Error::PairingRequestLimit
            | Error::ApprovedPairTokenMissing
            | Error::InvalidQueuedPrompt
            | Error::PromptQueueFull
            | Error::AttentionItemTooLarge
            | Error::AttentionPaneMismatch
            | Error::AgentRuntimeTooLarge
            | Error::StaleAgentGeneration
            | Error::NewOutboxHasProgress
            | Error::IncompleteOutboxRecord
            | Error::InvalidOutboxEnvelope
            | Error::AgentOutboxFull
            | Error::InvalidPartialWriteReceipt
            | Error::NativeWriteAttemptsExhausted
            | Error::NativeMessageIncomplete
            | Error::InvalidNativeRequestIdentity
            | Error::PublicRequestTooLarge
            | Error::PendingRequestsTooLarge
            | Error::NativeRequestNotFound
            | Error::NativeEffectNotFound
            | Error::NativeEffectNotPending
            | Error::NativeEffectAlreadyStarted
            | Error::InvalidTranscriptSequence
            | Error::TranscriptMessageTooLarge
            | Error::TranscriptMutation
            | Error::StaleTranscriptReplay
            | Error::InvalidTranscriptPageLimit
            | Error::TranscriptPageTooLarge
            | Error::InvalidEditorFile
            | Error::InvalidFileHistoryLimit
            | Error::InvalidFileReplacement
            | Error::InvalidAvatar => ErrorKind::InvalidParams,
            _ => ErrorKind::InternalError,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        if matches!(
            e,
            rusqlite::Error::SqliteFailure(code, _)
                if code.code == rusqlite::ErrorCode::DiskFull
        ) {
            Self::DiskFull
        } else {
            Self::Sql(e)
        }
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: u64,
    pub method: String,
    pub params: Value,
}

pub struct Mutation {
    pub result: Value,
    pub events: Vec<Event>,
    pub repeated: bool,
}

pub struct Snapshot {
    pub cursor: u64,
    pub sections: Vec<(String, Value)>,
}

pub struct Store {
    pub(crate) connection: Connection,
    pub db_id: String,
    /// The database file, for the checkpoint's own connection.
    pub(crate) path: PathBuf,
    /// The change counter when the length of the log was last looked at (`checkpoint_due`).
    pub(crate) log_seen: Cell<u64>,
    pub(crate) resting: crate::resting::Resting,
}

/// The only database write capability exposed to engine mutations.
///
/// Its driver transaction stays private to this crate. Domain modules add
/// named operations to this type so callers cannot execute arbitrary SQL.
pub struct Change<'connection> {
    pub(crate) transaction: Transaction<'connection>,
    /// The paired device the change is made for, when its actor is one: a pane the change makes is
    /// recorded as that device's (ADR 0164), so a revocation can offer to close it.
    pub(crate) device: Option<String>,
}

impl<'connection> Change<'connection> {
    pub(crate) fn new(transaction: Transaction<'connection>, device: Option<String>) -> Self {
        Self {
            transaction,
            device,
        }
    }
}

impl Change<'_> {
    pub(crate) fn connection(&self) -> &Connection {
        &self.transaction
    }
}

pub(crate) fn backup_before_migration(connection: &Connection, directory: &Path) -> Result<()> {
    let backups = crate::backups::folder(directory);
    fs::create_dir_all(&backups)?;
    set_private_dir(&backups)?;
    crate::backups::remove_parts(&backups)?;
    let id = Uuid::new_v4();
    let part = backups.join(crate::backups::part_name(SCHEMA_VERSION, id));
    let final_path = backups.join(crate::backups::file_name(SCHEMA_VERSION, id));
    let copied = (|| -> Result<()> {
        connection.backup("main", &part, None)?;
        set_private_file(&part)?;
        // Flushing needs a handle that can write; Windows refuses a read-only one.
        fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
        rename_no_replace(&part, &final_path)?;
        Ok(())
    })();
    if copied.is_err() {
        // ignored: the first error (such as a full disk) is returned, not that of the cleanup.
        let _ = fs::remove_file(&part);
        // ignored: SQLite may leave a rollback journal beside a failed copy.
        let _ = fs::remove_file(crate::backups::part_journal_path(&part));
    }
    copied?;
    sync_directory(&backups)?;
    Ok(())
}

impl Store {
    pub fn open(directory: &Path) -> Result<Self> {
        fs::create_dir_all(directory)?;
        set_private_dir(directory)?;
        let path = directory.join("soyeht.db");
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(Error::DatabasePathIsSymlink);
        }
        let existed = path.exists();
        let mut connection = Connection::open(&path)?;
        set_private_file(&path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::FutureVersion(version));
        }
        connection.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
        )?;
        crate::checkpoint::watch_commits(&connection);
        if version < SCHEMA_VERSION {
            if existed {
                backup_before_migration(&connection, directory)?;
            }
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if version < 1 {
                tx.execute_batch(include_str!("../migrations/001-initial.sql"))?;
                tx.execute(
                    "INSERT INTO metadata(key,value) VALUES ('db_id',?1),('engine_generation','0')",
                    [Uuid::new_v4().to_string()],
                )?;
            }
            if version < 2 {
                tx.execute_batch(include_str!("../migrations/002-client-state.sql"))?;
            }
            if version < 3 {
                crate::english_values::migrate(&tx)?;
            }
            if version < 4 {
                tx.execute_batch(include_str!("../migrations/004-agent-sessions.sql"))?;
            }
            if version < 5 {
                tx.execute_batch(include_str!("../migrations/005-native-replay.sql"))?;
            }
            if version < 6 {
                tx.execute_batch(include_str!("../migrations/006-agent-auth-snapshot.sql"))?;
            }
            if version < 7 {
                tx.execute_batch(include_str!("../migrations/007-workspace-tasks.sql"))?;
            }
            if version < 8 {
                tx.execute_batch(include_str!("../migrations/008-task-reviews.sql"))?;
            }
            if version < 9 {
                tx.execute_batch(include_str!("../migrations/009-task-block-retries.sql"))?;
            }
            if version < 10 {
                tx.execute_batch(include_str!("../migrations/010-agent-pane-role.sql"))?;
            }
            if version < 11 {
                tx.execute_batch(include_str!("../migrations/011-usage-readings.sql"))?;
            }
            if version < 12 {
                tx.execute_batch(include_str!("../migrations/012-editor-files.sql"))?;
            }
            if version < 13 {
                tx.execute_batch(include_str!(
                    "../migrations/013-editor-project-replacements.sql"
                ))?;
            }
            if version < 14 {
                tx.execute_batch(include_str!("../migrations/014-language-servers.sql"))?;
            }
            if version < 15 {
                tx.execute_batch(include_str!("../migrations/015-editor-agent-reviews.sql"))?;
            }
            if version < 16 {
                tx.execute_batch(include_str!("../migrations/016-web-session-grants.sql"))?;
            }
            if version < 17 {
                tx.execute_batch(include_str!("../migrations/017-web-permissions.sql"))?;
            }
            if version < 18 {
                tx.execute_batch(include_str!(
                    "../migrations/018-web-permission-operations.sql"
                ))?;
            }
            if version < 19 {
                tx.execute_batch(include_str!(
                    "../migrations/019-agent-prompt-attachments.sql"
                ))?;
            }
            if version < 20 {
                tx.execute_batch(include_str!("../migrations/020-writing-documents.sql"))?;
            }
            if version < 21 {
                tx.execute_batch(include_str!("../migrations/021-writing-create-intents.sql"))?;
            }
            if version < 22 {
                tx.execute_batch(include_str!("../migrations/022-agent-model-refusals.sql"))?;
            }
            if version < 23 {
                tx.execute_batch(include_str!("../migrations/023-writing-full-width.sql"))?;
            }
            migrations::apply_recent_migrations(&tx, version)?;
            tx.commit()?;
        }
        let db_id =
            connection.query_row("SELECT value FROM metadata WHERE key='db_id'", [], |row| {
                row.get(0)
            })?;
        crate::statement_cost::watch(&connection);
        Ok(Self {
            connection,
            db_id,
            path,
            log_seen: Cell::new(0),
            resting: Default::default(),
        })
    }

    /// This connection belongs only to the engine. All writes use its transaction.
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// The metadata entry `key`; `value` is stored under it first when there is none.
    pub fn metadata_or_insert(&self, key: &str, value: &str) -> Result<String> {
        self.connection.execute(
            "INSERT OR IGNORE INTO metadata(key,value) VALUES (?1,?2)",
            [key, value],
        )?;
        Ok(self
            .connection
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get(0)
            })?)
    }

    pub fn next_engine_generation(&mut self) -> Result<u64> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let prior: String = tx.query_row(
            "SELECT value FROM metadata WHERE key='engine_generation'",
            [],
            |row| row.get(0),
        )?;
        let next = prior
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(Error::InvalidEngineGeneration)?;
        tx.execute(
            "UPDATE metadata SET value=?1 WHERE key='engine_generation'",
            [next.to_string()],
        )?;
        tx.commit()?;
        Ok(next)
    }

    pub fn mutate<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        apply: F,
    ) -> Result<Mutation>
    where
        F: FnOnce(&Change<'_>) -> Result<(Value, Vec<(String, Value)>)>,
    {
        self.mutate_as(scope, key, fingerprint, None, apply)
    }

    pub fn mutate_as<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        actor: Option<&Value>,
        apply: F,
    ) -> Result<Mutation>
    where
        F: FnOnce(&Change<'_>) -> Result<(Value, Vec<(String, Value)>)>,
    {
        if scope.is_empty() || key.is_empty() || key.len() > 128 {
            return Err(Error::InvalidIdempotencyKey);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let change = Change::new(
            transaction,
            actor.and_then(|actor| actor["deviceId"].as_str().map(str::to_owned)),
        );
        let previous: Option<(String, String)> = change
            .transaction
            .query_row(
                "SELECT fingerprint,result FROM idempotency WHERE scope=?1 AND key=?2",
                params![scope, key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((prior, result)) = previous {
            if prior != fingerprint {
                return Err(Error::IdempotencyConflict);
            }
            return Ok(Mutation {
                result: serde_json::from_str(&result)?,
                events: Vec::new(),
                repeated: true,
            });
        }
        let (result, pending) = apply(&change)?;
        let mut events = Vec::new();
        let at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let now = Utc::now().timestamp();
        for (method, mut payload) in pending {
            let object = payload
                .as_object_mut()
                .ok_or(Error::EventParametersNotObject)?;
            change.transaction.execute(
                "INSERT INTO events(method,params,created_unix) VALUES (?1,'{}',?2)",
                params![method, now],
            )?;
            let id = change.transaction.last_insert_rowid() as u64;
            object.insert("eventId".into(), json!(id.to_string()));
            object.insert("at".into(), json!(at));
            if let Some(actor) = actor {
                object.entry("actor").or_insert_with(|| actor.clone());
            }
            change.transaction.execute(
                "UPDATE events SET params=?1 WHERE id=?2",
                params![serde_json::to_string(&payload)?, id as i64],
            )?;
            events.push(Event {
                id,
                method,
                params: payload,
            });
        }
        change.transaction.execute("INSERT INTO idempotency(scope,key,fingerprint,result,created_unix,actor) VALUES (?1,?2,?3,?4,?5,?6)", params![scope,key,fingerprint,serde_json::to_string(&result)?,now,actor.map(serde_json::to_string).transpose()?])?;
        change.transaction.commit()?;
        Ok(Mutation {
            result,
            events,
            repeated: false,
        })
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        let tx = self.connection.transaction()?;
        let cursor = cursor(&tx)?;
        let workspaces = rows_json(
            &tx,
            "SELECT payload FROM workspaces WHERE closed=0 ORDER BY created_seq",
        )?;
        let panes = rows_json(
            &tx,
            "SELECT payload FROM panes WHERE closed=0 ORDER BY created_seq",
        )?;
        let devices = rows_json(
            &tx,
            "SELECT payload FROM devices WHERE revoked=0 ORDER BY id",
        )?;
        let mut requests = rows_json(
            &tx,
            "SELECT json_object('kind',CASE method WHEN 'session/request_permission' THEN 'permission' ELSE 'elicitation' END,'request',json(public)) FROM agent_requests WHERE result IS NULL AND method IN ('session/request_permission','elicitation/create') AND pane_id IN (SELECT id FROM panes WHERE closed=0) ORDER BY request_id",
        )?;
        requests.extend(crate::web::permission_snapshot(&tx)?);
        let tasks = rows_json(
            &tx,
            "SELECT t.payload FROM tasks t JOIN workspaces w ON w.id=t.workspace_id \
             WHERE w.closed=0 ORDER BY t.workspace_id,t.priority_rank,t.ordinal",
        )?;
        let loops = rows_json(
            &tx,
            "SELECT json_object('paneId',l.pane_id,'config',json(l.payload)) FROM task_loops l \
             JOIN panes p ON p.id=l.pane_id WHERE p.closed=0 ORDER BY l.pane_id",
        )?;
        let files = crate::editor::snapshot_files(&tx)?;
        let sections = vec![
            ("workspaces".into(), json!(workspaces)),
            ("panes".into(), json!(panes)),
            ("devices".into(), json!(devices)),
            ("requests".into(), json!(requests)),
            ("tasks".into(), json!(tasks)),
            ("loops".into(), json!(loops)),
            ("files".into(), json!(files)),
            (
                "attention".into(),
                json!(rows_json(
                    &tx,
                    "SELECT a.payload FROM agent_attention a JOIN panes p ON p.id=a.pane_id WHERE p.closed=0 ORDER BY a.ordinal"
                )?),
            ),
        ];
        tx.commit()?;
        Ok(Snapshot { cursor, sections })
    }

    pub fn replay(&mut self, since: u64) -> Result<(u64, Vec<Event>)> {
        self.replay_limit(since, None)
    }

    pub fn replay_page(&mut self, since: u64, limit: usize) -> Result<(u64, Vec<Event>)> {
        self.replay_limit(since, Some(limit))
    }

    fn replay_limit(&mut self, since: u64, limit: Option<usize>) -> Result<(u64, Vec<Event>)> {
        let tx = self.connection.transaction()?;
        let through = cursor(&tx)?;
        if since > through {
            return Err(Error::CursorAhead);
        }
        let first: Option<i64> =
            tx.query_row("SELECT MIN(id) FROM events", [], |row| row.get(0))?;
        if since
            < first
                .map(|n| n as u64)
                .unwrap_or(through.saturating_add(1))
                .saturating_sub(1)
        {
            return Err(Error::CursorTooOld);
        }
        let bound = limit.map_or(i64::MAX, |n| n as i64);
        let mut statement = tx.prepare(
            "SELECT id,method,params FROM events WHERE id>?1 AND id<=?2 ORDER BY id LIMIT ?3",
        )?;
        let rows = statement.query_map(params![since as i64, through as i64, bound], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut events = Vec::new();
        for row in rows {
            let (id, method, raw) = row?;
            events.push(Event {
                id: u64::try_from(id).map_err(|_| Error::NegativeEventId)?,
                method,
                params: serde_json::from_str(&raw)?,
            });
        }
        drop(statement);
        tx.commit()?;
        Ok((through, events))
    }

    /// Deletes the rows that are too old to be asked for.
    pub fn prune(&mut self) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = cursor(&tx)?;
        tx.execute(
            "DELETE FROM events WHERE id<=?1 OR created_unix<?2",
            params![
                current.saturating_sub(soyeht_protocol::limits::EVENT_COUNT as u64) as i64,
                Utc::now().timestamp() - soyeht_protocol::limits::EVENT_DAYS as i64 * 86400
            ],
        )?;
        let day_ago = Utc::now().timestamp() - 86400;
        tx.execute("DELETE FROM idempotency WHERE created_unix<?1", [day_ago])?;
        // A message of `pane.view.say` whose outcome nobody recorded is remembered as long as a
        // receipt; the intents of other inputs are the engine's sweep's to drop.
        tx.execute(
            "DELETE FROM input_intents WHERE operation_key LIKE ?1 AND created_unix<?2",
            params![format!("{MESSAGE_OPERATION}%"), day_ago],
        )?;
        tx.execute(
            "DELETE FROM pair_requests WHERE expires_unix<=?1",
            [Utc::now().timestamp()],
        )?;
        tx.execute(
            "DELETE FROM pair_windows WHERE expires_unix<=?1",
            [Utc::now().timestamp()],
        )?;
        let now_ms = Utc::now().timestamp_millis();
        crate::terminal_messages::prune(&tx, now_ms)?;
        crate::agents::prune_requests(&tx, now_ms)?;
        tx.commit()?;
        Ok(())
    }
}

fn cursor(connection: &Connection) -> Result<u64> {
    let id: i64 = connection
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='events'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    u64::try_from(id).map_err(|_| Error::NegativeEventCursor)
}

fn rows_json(connection: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
}
