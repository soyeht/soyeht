//! What the local history of a file keeps: every version recorded here, up to a number of versions
//! and of bytes, and the newest few whatever their size.

use super::{StoredFileVersion, decimal_to_i64, to_i64, validate_version};
use crate::database::{Change, Error, Result};
use rusqlite::params;

/// The newest versions that stay however large they are. Restoring a version in a conflict records
/// the two texts it replaces, and the save after it a third: over half of the byte limit each,
/// they would push out the draft, which is in no other place.
const KEPT_WHATEVER_THEIR_SIZE: usize = 3;

impl Change<'_> {
    /// Adds a version to the history of its file. A revision names one version, so a text that was
    /// not saved under a revision of its own, as one that lost a conflict, takes the next free one.
    pub fn record_file_version(&self, version: &StoredFileVersion) -> Result<()> {
        validate_version(version.clone())?;
        self.transaction.execute(
            "INSERT INTO editor_file_versions(version_id,file_id,revision,created_at,author,content,byte_count) VALUES (?1,?2,MAX(?3,(SELECT COALESCE(MAX(revision)+1,0) FROM editor_file_versions WHERE file_id=?2)),?4,?5,?6,?7)",
            params![
                version.version.version_id,
                version.version.file_id,
                decimal_to_i64(&version.version.revision)?,
                version.version.created_at,
                serde_json::to_string(&version.version.author)?,
                version.content.as_str(),
                to_i64(version.content.len() as u64)?,
            ],
        )?;
        prune_history(self, &version.version.file_id)
    }
}

fn prune_history(change: &Change<'_>, file_id: &str) -> Result<()> {
    let mut statement = change.transaction.prepare(
        "SELECT ordinal,byte_count FROM editor_file_versions WHERE file_id=?1 ORDER BY ordinal DESC",
    )?;
    let rows = statement.query_map([file_id], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut retained_bytes = 0_u64;
    let mut delete = Vec::new();
    for (index, row) in rows.enumerate() {
        let (ordinal, bytes) = row?;
        let bytes = u64::try_from(bytes).map_err(|_| Error::InvalidEditorFile)?;
        retained_bytes = retained_bytes.saturating_add(bytes);
        if index >= soyeht_protocol::limits::EDITOR_HISTORY_VERSIONS
            || (index >= KEPT_WHATEVER_THEIR_SIZE
                && retained_bytes > soyeht_protocol::limits::EDITOR_HISTORY_BYTES as u64)
        {
            delete.push(ordinal);
        }
    }
    drop(statement);
    for ordinal in delete {
        change.transaction.execute(
            "DELETE FROM editor_file_versions WHERE ordinal=?1",
            [ordinal],
        )?;
    }
    Ok(())
}
