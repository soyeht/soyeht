//! What the clients are told about a file.

use super::EditorFile;
use crate::database::{Error, Result};
use soyeht_protocol::FileDocument;

pub fn document(file: &EditorFile) -> Result<FileDocument> {
    let text = file.draft_text.as_deref().unwrap_or(&file.disk_text);
    let line_count = text.bytes().filter(|byte| *byte == b'\n').count() + 1;
    document_of_lines(file, line_count)
}

/// [`document`] for a caller that knows how many lines the text has: they are not counted again.
pub fn document_of_lines(file: &EditorFile, line_count: usize) -> Result<FileDocument> {
    let text = file.draft_text.as_ref().unwrap_or(&file.disk_text);
    Ok(FileDocument {
        file_id: file.file_id.clone(),
        pane_id: file.pane_id.clone().ok_or(Error::InvalidEditorFile)?,
        workspace_id: file.workspace_id.clone(),
        path: file.relative_path.clone(),
        language: file.language.clone(),
        revision: file.revision.to_string(),
        disk_revision: file.disk_revision.to_string(),
        line_count: line_count as u32,
        byte_count: text.len().to_string(),
        dirty: file.draft_text.is_some(),
        conflicted: file.conflict_text.is_some(),
        watching: file.watching,
    })
}
