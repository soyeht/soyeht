//! The migrations from version 24 on, which `Store::open` applies after the earlier ones.

use super::Result;
use rusqlite::Transaction;

pub(super) fn apply_recent_migrations(tx: &Transaction<'_>, version: u32) -> Result<()> {
    if version < 24 {
        tx.execute_batch(include_str!(
            "../../migrations/024-workspace-created-sequence.sql"
        ))?;
    }
    if version < 25 {
        tx.execute_batch(include_str!("../../migrations/025-agent-message-rate.sql"))?;
    }
    if version < 26 {
        tx.execute_batch(include_str!("../../migrations/026-harness-readiness.sql"))?;
    }
    if version < 27 {
        tx.execute_batch(include_str!(
            "../../migrations/027-pane-created-sequence.sql"
        ))?;
    }
    if version < 28 {
        tx.execute_batch(include_str!("../../migrations/028-push-registrations.sql"))?;
    }
    if version < 29 {
        tx.execute_batch(include_str!("../../migrations/029-editor-tabs.sql"))?;
    }
    if version < 30 {
        tx.execute_batch(include_str!(
            "../../migrations/030-prompt-attachment-files.sql"
        ))?;
        drop_legacy_prompt_attachments(tx)?;
    }
    if version < 31 {
        tx.execute_batch(include_str!("../../migrations/031-harness-sign-in.sql"))?;
        crate::harness_sign_in::adopt_pane_choices(tx)?;
    }
    if version < 32 {
        tx.execute_batch(include_str!("../../migrations/032-usage-opencode.sql"))?;
    }
    if version < 33 {
        tx.execute_batch(include_str!("../../migrations/033-project-trust.sql"))?;
    }
    if version < 34 {
        if lacks_column(tx, "input_intents", "created_unix")? {
            tx.execute_batch(include_str!("../../migrations/034-input-intent-time.sql"))?;
        }
        tx.execute_batch("PRAGMA user_version = 34;")?;
    }
    if version < 35 {
        tx.execute_batch(include_str!(
            "../../migrations/035-adapter-acknowledgements.sql"
        ))?;
    }
    if version < 36 {
        tx.execute_batch(include_str!("../../migrations/036-pairing-nodes.sql"))?;
    }
    if version < 37 {
        if lacks_column(tx, "panes", "created_by")? {
            tx.execute_batch("ALTER TABLE panes ADD COLUMN created_by TEXT;")?;
        }
        tx.execute_batch(include_str!("../../migrations/037-device-notices.sql"))?;
    }
    if version < 38 {
        tx.execute_batch(include_str!("../../migrations/038-avatars.sql"))?;
    }
    if version < 39 {
        // A database built by a test from a few tables has no transcript to total.
        if has_table(tx, "agent_transcript")? && has_table(tx, "agent_replay_transcript")? {
            tx.execute_batch(include_str!(
                "../../migrations/039-agent-transcript-total.sql"
            ))?;
        } else {
            tx.execute_batch("PRAGMA user_version = 39;")?;
        }
    }
    if version < 40 {
        // A database built by a test from a few tables has no avatars to build.
        if has_table(tx, "avatars")? {
            for (column, definition) in [
                ("build_state", "TEXT NOT NULL DEFAULT 'none'"),
                ("build_failure", "TEXT"),
                ("package_hash", "TEXT"),
                ("package_files", "TEXT"),
            ] {
                if lacks_column(tx, "avatars", column)? {
                    tx.execute_batch(&format!(
                        "ALTER TABLE avatars ADD COLUMN {column} {definition};"
                    ))?;
                }
            }
        }
        tx.execute_batch(include_str!("../../migrations/040-avatar-builds.sql"))?;
    }
    if version < 41 {
        tx.execute_batch(include_str!("../../migrations/041-moves.sql"))?;
    }
    if version < 42 {
        // A database built by a test from a few tables has no moves to add the columns to, and one
        // whose version was set back has them already.
        if lacks_column(tx, "moves", "repository")? {
            tx.execute_batch(include_str!("../../migrations/042-moves-arrival-work.sql"))?;
        } else {
            tx.execute_batch("PRAGMA user_version = 42;")?;
        }
    }
    if version < 43 {
        tx.execute_batch(include_str!("../../migrations/043-terminal-messages.sql"))?;
    }
    if version < 44 {
        let sql = include_str!("../../migrations/044-editor-history-sizes.sql");
        index_table(tx, "editor_file_versions", sql, 44)?;
    }
    if version < 45 {
        let sql = include_str!("../../migrations/045-agent-requests-prune.sql");
        index_table(tx, "agent_requests", sql, 45)?;
    }
    Ok(())
}

/// Applies the migration to `version` that indexes `table`. A database built by a test from a few
/// tables may not have it.
fn index_table(tx: &Transaction<'_>, table: &str, sql: &str, version: u32) -> Result<()> {
    if has_table(tx, table)? {
        tx.execute_batch(sql)?;
    }
    Ok(tx.execute_batch(&format!("PRAGMA user_version = {version};"))?)
}

fn has_table(tx: &Transaction<'_>, table: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )?)
}

/// Whether `table` exists and has no `column` yet: a migration that adds one runs again on a
/// database whose version was set back (as the tests of earlier migrations do), and SQLite cannot
/// add a column twice.
fn lacks_column(tx: &Transaction<'_>, table: &str, column: &str) -> Result<bool> {
    let (columns, found): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(name=?2), 0) FROM pragma_table_info(?1)",
        [table, column],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(columns > 0 && found == 0)
}

/// Version 30 names queued attachments by engine-owned paths. A prompt queued
/// with the earlier byte reference cannot be delivered, so it keeps its text.
fn drop_legacy_prompt_attachments(tx: &Transaction<'_>) -> Result<()> {
    for (table, field) in [
        ("agent_prompt_queue", "$.attachments"),
        ("agent_runtime", "$.active.attachments"),
    ] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            tx.execute(
                &format!(
                    "UPDATE {table} SET payload=json_remove(payload,?1) \
                     WHERE json_type(payload,?1) IS NOT NULL"
                ),
                [field],
            )?;
        }
    }
    Ok(())
}
