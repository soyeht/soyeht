use super::creation::{
    canonical_inside, create_contained_directories, validate_relative_creation_path,
};
use super::schedule::{WATCH_INTERVAL_MS, save_backoff, watch_backoff};
use super::{
    project_files::ProjectFile,
    project_reader::{ProjectReader, disk_text, list_project_files},
    save_failure::ReadOnly,
    syntax_trees::Syntax,
    text_refusal::TextRefusal,
};
use crate::{errors, errors::Result, streak::Streak};
use soyeht_editor::{
    AppliedEdit, AppliedStep, EditHistory, EditStep, HistoryDirection, Replay, SyntaxDocument,
    TextBuffer, Tree,
};
use soyeht_protocol::{FileAuthor, FileDocument, TextEdit, TextPosition, shared_text::SharedText};
use soyeht_store::editor::{EditorFile, document_of_lines};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Shared with project searches that run off the Core lock (ADR 0079).
pub trait FileSystemPort: Send + Sync {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    fn project_files(&self, root: &Path) -> io::Result<Vec<ProjectFile>>;
    fn read_text(&self, path: &Path, limit: usize) -> io::Result<String>;
    /// Whether the file holds exactly `expected`. A port that can compare without reading the
    /// whole file into memory says so by overriding this.
    fn text_matches(&self, path: &Path, expected: &str) -> io::Result<bool> {
        let limit = soyeht_protocol::limits::EDITOR_HISTORY_BYTES;
        Ok(self.read_text(path, limit)? == expected)
    }
    fn read_binary(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>>;
    fn write_text_if_unchanged(
        &self,
        path: &Path,
        expected: &str,
        text: &str,
        read_only: ReadOnly,
    ) -> io::Result<bool>;
    fn creation_target_exists(&self, root: &Path, relative: &Path) -> io::Result<bool>;
    fn create_empty_text(&self, root: &Path, relative: &Path) -> io::Result<PathBuf>;
    /// Creates a file that is gone with its whole text at once (see `creation`).
    fn create_text_if_absent(&self, root: &Path, rel: &Path, text: &str) -> io::Result<PathBuf>;
    fn create_binary_if_absent_or_matching(
        &self,
        root: &Path,
        relative: &Path,
        bytes: &[u8],
    ) -> io::Result<PathBuf>;
}

#[derive(Default)]
pub struct SystemFiles;

impl FileSystemPort for SystemFiles {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        soyeht_platform::fs::canonicalize(path)
    }

    fn project_files(&self, root: &Path) -> io::Result<Vec<ProjectFile>> {
        super::project_files::enumerate_project_files(root)
    }

    fn read_text(&self, path: &Path, limit: usize) -> io::Result<String> {
        let metadata = fs::metadata(path)?;
        super::text_compare::require_regular_file(&metadata)?;
        if metadata.len() > limit as u64 {
            return Err(TextRefusal::TooLarge.into());
        }
        let bytes = fs::read(path)?;
        if bytes.len() > limit {
            return Err(TextRefusal::TooLarge.into());
        }
        String::from_utf8(bytes).map_err(|_| TextRefusal::NotText.into())
    }

    fn text_matches(&self, path: &Path, expected: &str) -> io::Result<bool> {
        super::text_compare::file_holds(path, expected)
    }

    fn read_binary(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        let metadata = fs::symlink_metadata(path)?;
        let limit = u64::try_from(limit)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "binary limit is invalid"))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "asset is not a regular file within the writing image limit",
            ));
        }
        let bytes = fs::read(path)?;
        if bytes.is_empty()
            || u64::try_from(bytes.len())
                .ok()
                .is_none_or(|size| size > limit)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "asset is outside the writing image limit",
            ));
        }
        Ok(bytes)
    }

    fn write_text_if_unchanged(
        &self,
        path: &Path,
        expected: &str,
        text: &str,
        read_only: ReadOnly,
    ) -> io::Result<bool> {
        // One writer per file between the comparison and the rename (see `write_lock`).
        super::write_lock::exclusive(path, || {
            if !self.text_matches(path, expected)? {
                // A file that is no longer text, or too large, says so, as a read does.
                self.read_text(path, soyeht_protocol::limits::EDITOR_HISTORY_BYTES)?;
                return Ok(false);
            }
            let permissions = fs::metadata(path)?.permissions();
            if read_only == ReadOnly::Refuse && permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "file is read-only",
                ));
            }
            // The file keeps its own permissions, and the temporary one is owner-only until it
            // does, so a private file's text is never readable by more people than before.
            soyeht_platform::fs::write_atomic(
                path,
                text.as_bytes(),
                soyeht_platform::fs::WriteMode::KeepPermissions,
            )
            .map(|()| true)
        })
    }

    fn creation_target_exists(&self, root: &Path, relative: &Path) -> io::Result<bool> {
        let root = soyeht_platform::fs::canonicalize(root)?;
        validate_relative_creation_path(relative)?;
        let target = root.join(relative);
        match fs::symlink_metadata(&target) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "document target cannot be a symbolic link",
                    ));
                }
                canonical_inside(&root, &target)?;
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn create_empty_text(&self, root: &Path, relative: &Path) -> io::Result<PathBuf> {
        let root = soyeht_platform::fs::canonicalize(root)?;
        validate_relative_creation_path(relative)?;
        let parent = create_contained_directories(&root, relative)?;
        let filename = relative.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "document filename is missing")
        })?;
        let target = parent.join(filename);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(file) => file.sync_all()?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(&target)?;
                if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "document target already exists",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
        soyeht_platform::fs::sync_directory(&parent)?;
        canonical_inside(&root, &target)
    }

    fn create_text_if_absent(&self, root: &Path, rel: &Path, text: &str) -> io::Result<PathBuf> {
        super::creation::create_text_if_absent(root, rel, text)
    }

    fn create_binary_if_absent_or_matching(
        &self,
        root: &Path,
        relative: &Path,
        bytes: &[u8],
    ) -> io::Result<PathBuf> {
        if bytes.is_empty() || bytes.len() > soyeht_protocol::limits::WRITING_IMAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "writing image is outside the byte budget",
            ));
        }
        super::creation::create_bytes_if_absent(root, relative, bytes)
    }
}

pub(super) struct OpenDocument {
    pub(super) file: EditorFile,
    pub(super) syntax: Syntax,
    history: EditHistory,
    pub(super) save_due_ms: Option<i64>,
    pub(super) watch_due_ms: i64,
    pub(super) save_backoff: Streak,
    pub(super) watch_backoff: Streak,
    pub(super) save_state: super::schedule::SaveState,
}

pub struct Service {
    pub(super) files: Arc<dyn FileSystemPort>,
    pub(super) open: BTreeMap<String, OpenDocument>,
    /// Log lines of applied background disk jobs, until the next tick returns them.
    pub(super) records: Vec<soyeht_platform::log::Line>,
    /// Trees that nothing shows any more, until the next tick has a job let go of them.
    pub(super) retired_trees: Vec<Tree>,
    /// Counts each use of a file's colors, to tell which files were used last.
    pub(super) tree_uses: u64,
}

pub struct ResolvedPath {
    pub canonical: PathBuf,
    pub relative: String,
}

pub struct PreparedEdit {
    pub file: EditorFile,
    pub changed_lines: Vec<u32>,
    /// The text of `file`, and the edits that made it, one set after the other; a plain write has
    /// exactly one.
    buffer: TextBuffer,
    applied: Vec<Vec<AppliedEdit>>,
    history: HistoryChange,
    pub cursor: Option<TextPosition>,
}

impl PreparedEdit {
    /// What the clients are told about the file. The lines are counted already.
    pub fn document(&self) -> Result<FileDocument> {
        document_of_lines(&self.file, self.buffer.line_count()).map_err(errors::storage)
    }
}

enum HistoryChange {
    Record { base: u64, step: EditStep },
    Replay(HistoryDirection),
}

impl Service {
    pub fn new(files: Box<dyn FileSystemPort>) -> Self {
        Self {
            files: Arc::from(files),
            open: BTreeMap::new(),
            records: Vec::new(),
            retired_trees: Vec::new(),
            tree_uses: 0,
        }
    }

    pub fn restore(&mut self, file: EditorFile, now_ms: i64) {
        let save_due_ms = (file.draft_text.is_some() && file.conflict_text.is_none())
            .then_some(now_ms.saturating_add(autosave_ms()));
        self.insert_open(file, None, save_due_ms);
    }

    pub fn resolve(&self, workspace_root: &Path, requested: &str) -> Result<ResolvedPath> {
        resolve_in(&*self.files, workspace_root, requested)
    }

    pub fn resolve_absolute(
        &self,
        workspace_root: &Path,
        requested: &Path,
    ) -> Result<ResolvedPath> {
        if !requested.is_absolute() {
            return Err(errors::invalid("Language result path must be absolute"));
        }
        let root = self
            .files
            .canonicalize(workspace_root)
            .map_err(errors::workspace_root)?;
        let target = self.files.canonicalize(requested).map_err(errors::io)?;
        contained_path(&root, target)
    }

    pub fn resolve_absolute_if_contained(
        &self,
        workspace_root: &Path,
        requested: &Path,
    ) -> Result<Option<ResolvedPath>> {
        if !requested.is_absolute() {
            return Err(errors::invalid("Agent file path must be absolute"));
        }
        let root = self
            .files
            .canonicalize(workspace_root)
            .map_err(errors::workspace_root)?;
        let target = match self.files.canonicalize(requested) {
            Ok(target) => target,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(errors::io(error)),
        };
        if target == root || !target.starts_with(&root) {
            return Ok(None);
        }
        contained_path(&root, target).map(Some)
    }

    pub fn read_disk(&self, path: &Path) -> Result<SharedText> {
        read_disk_from(&*self.files, path)
    }

    pub fn read_binary(&self, path: &Path, limit: usize) -> Result<Vec<u8>> {
        self.files.read_binary(path, limit).map_err(|error| {
            if error.kind() == io::ErrorKind::InvalidData {
                errors::invalid(error.to_string())
            } else {
                errors::io(error)
            }
        })
    }

    pub fn project_files(&self, workspace_root: &Path) -> Result<Vec<ProjectFile>> {
        list_project_files(&*self.files, workspace_root)
    }

    /// A reader for one workspace's files that a search uses off the lock.
    pub fn project_reader(&self, workspace_id: &str) -> ProjectReader {
        let open = self
            .open
            .values()
            .filter(|open| open.file.workspace_id == workspace_id)
            .map(|open| (open.file.relative_path.clone(), text_of(&open.file).clone()))
            .collect();
        ProjectReader {
            files: Arc::clone(&self.files),
            open,
        }
    }

    pub fn creation_target_exists(&self, workspace_root: &Path, relative: &str) -> Result<bool> {
        self.files
            .creation_target_exists(workspace_root, Path::new(relative))
            .map_err(creation_error)
    }

    pub fn create_empty_text(&self, workspace_root: &Path, relative: &str) -> Result<PathBuf> {
        self.files
            .create_empty_text(workspace_root, Path::new(relative))
            .map_err(creation_error)
    }

    pub fn create_binary_if_absent_or_matching(
        &self,
        workspace_root: &Path,
        relative: &str,
        bytes: &[u8],
    ) -> Result<PathBuf> {
        self.files
            .create_binary_if_absent_or_matching(workspace_root, Path::new(relative), bytes)
            .map_err(creation_error)
    }

    pub fn project_disk_text(&self, file: &ProjectFile) -> Result<Option<String>> {
        disk_text(&*self.files, file)
    }

    pub fn current_disk(&self, workspace_root: &Path, file: &EditorFile) -> Result<SharedText> {
        let path = self.resolve(workspace_root, &file.relative_path)?;
        self.read_disk(&path.canonical)
    }

    pub fn save_disk(
        &self,
        workspace_root: &Path,
        file: &EditorFile,
        expected: &str,
        text: &str,
    ) -> Result<bool> {
        let path = self.resolve(workspace_root, &file.relative_path)?;
        self.files
            .write_text_if_unchanged(&path.canonical, expected, text, ReadOnly::Replace)
            .map_err(errors::io)
    }

    pub fn insert(&mut self, file: EditorFile) {
        self.insert_open(file, None, None);
    }

    /// Opens `file`, whose text `document` holds.
    pub fn insert_document(&mut self, file: EditorFile, document: SyntaxDocument) {
        self.insert_open(file, Some(document), None);
    }

    fn insert_open(
        &mut self,
        file: EditorFile,
        document: Option<SyntaxDocument>,
        save_due_ms: Option<i64>,
    ) {
        self.open.insert(
            file.file_id.clone(),
            OpenDocument {
                file,
                syntax: Syntax::new(document),
                history: EditHistory::default(),
                save_due_ms,
                watch_due_ms: 0,
                save_backoff: save_backoff(),
                watch_backoff: watch_backoff(),
                save_state: Default::default(),
            },
        );
    }

    pub fn stored(&self, file_id: &str) -> Result<&EditorFile> {
        self.open
            .get(file_id)
            .map(|item| &item.file)
            .ok_or_else(|| errors::not_found("Open file not found"))
    }

    pub fn stored_mut(&mut self, file_id: &str) -> Result<&mut EditorFile> {
        self.open
            .get_mut(file_id)
            .map(|item| &mut item.file)
            .ok_or_else(|| errors::not_found("Open file not found"))
    }

    /// The files open in the editor, each until its pane closes.
    pub(crate) fn open_files(&self) -> impl Iterator<Item = &EditorFile> {
        self.open.values().map(|item| &item.file)
    }

    pub fn is_open(&self, file_id: &str) -> bool {
        self.open.contains_key(file_id)
    }

    pub fn prepare_edit(
        &self,
        file_id: &str,
        base_revision: u64,
        edits: &[TextEdit],
        author: FileAuthor,
        now_ms: i64,
    ) -> Result<PreparedEdit> {
        self.prepare_recorded(
            file_id,
            base_revision,
            edits,
            (author, now_ms),
            EditStep::record,
        )
    }

    /// Prepares edits the engine built itself (find and replace) against the
    /// whole document as one undo transaction of their own.
    pub fn prepare_command_edit(
        &self,
        file_id: &str,
        base_revision: u64,
        edits: &[TextEdit],
        author: FileAuthor,
        now_ms: i64,
    ) -> Result<PreparedEdit> {
        let record = EditStep::record_command;
        self.prepare_recorded(file_id, base_revision, edits, (author, now_ms), record)
    }

    fn prepare_recorded(
        &self,
        file_id: &str,
        base_revision: u64,
        edits: &[TextEdit],
        (author, now_ms): (FileAuthor, i64),
        record: fn(&mut TextBuffer, &[TextEdit]) -> soyeht_editor::Result<AppliedStep>,
    ) -> Result<PreparedEdit> {
        let (item, mut buffer) = self.revision_buffer(file_id, base_revision)?;
        let recorded = record(&mut buffer, edits)?;
        let history = HistoryChange::Record {
            base: base_revision,
            step: recorded.step,
        };
        if edits.is_empty() {
            return Ok(PreparedEdit {
                file: item.file.clone(),
                changed_lines: Vec::new(),
                buffer,
                applied: Vec::new(),
                history,
                cursor: None,
            });
        }
        let replay = Replay {
            applied: vec![recorded.applied],
            cursor: recorded.cursor,
        };
        prepared_text(&item.file, buffer, replay, history, author, now_ms)
    }

    /// Replays the newest undo or redo transaction, or returns `None` when the
    /// history is empty or no longer matches `base_revision`.
    pub fn prepare_replay(
        &self,
        file_id: &str,
        base_revision: u64,
        direction: HistoryDirection,
        author: FileAuthor,
        now_ms: i64,
    ) -> Result<Option<PreparedEdit>> {
        let (item, mut buffer) = self.revision_buffer(file_id, base_revision)?;
        let Some(replay) = item.history.replay(direction, base_revision, &mut buffer)? else {
            return Ok(None);
        };
        let history = HistoryChange::Replay(direction);
        prepared_text(&item.file, buffer, replay, history, author, now_ms).map(Some)
    }

    fn revision_buffer(
        &self,
        file_id: &str,
        base_revision: u64,
    ) -> Result<(&OpenDocument, TextBuffer)> {
        let item = self
            .open
            .get(file_id)
            .ok_or_else(|| errors::not_found("Open file not found"))?;
        if item.file.revision != base_revision {
            return Err(errors::stale_version("File revision changed"));
        }
        let buffer = match item.document() {
            Some(document) => document.buffer().clone(),
            None => TextBuffer::new(text_of(&item.file).clone()),
        };
        Ok((item, buffer))
    }

    pub fn commit_edit(&mut self, prepared: PreparedEdit) {
        let Some(item) = self.open.get_mut(&prepared.file.file_id) else {
            return;
        };
        match prepared.history {
            HistoryChange::Record { base, step } => {
                item.history
                    .record(base, prepared.file.revision, step, prepared.file.updated_ms)
            }
            HistoryChange::Replay(direction) => {
                item.history.commit(direction, prepared.file.revision)
            }
        }
        if !prepared.applied.is_empty() {
            let now_ms = prepared.file.updated_ms;
            let unused = item
                .syntax
                .edited(prepared.buffer, &prepared.applied, now_ms);
            self.retired_trees.extend(unused);
            item.save_due_ms = Some(now_ms.saturating_add(autosave_ms()));
        }
        item.file = prepared.file;
    }

    /// The file as something other than an edit made it: a save, a change of the disk, another
    /// version. The colors stay when the text is the one it had.
    pub fn replace(&mut self, file: EditorFile, now_ms: i64) {
        if let Some(item) = self.open.get_mut(&file.file_id) {
            item.save_due_ms = (file.draft_text.is_some() && file.conflict_text.is_none())
                .then_some(now_ms.saturating_add(autosave_ms()));
            item.watch_due_ms = now_ms.saturating_add(WATCH_INTERVAL_MS);
            item.file = file;
            self.retired_trees.extend(item.follow_text());
        }
    }

    pub fn remove_pane(&mut self, pane_id: &str) {
        let retired = &mut self.retired_trees;
        self.open.retain(|_, item| {
            let stays = item.file.pane_id.as_deref() != Some(pane_id);
            if !stays {
                retired.extend(item.syntax.forget());
            }
            stays
        });
    }
}

/// The file `requested` names inside `workspace_root`, canonical and contained in it.
pub(crate) fn resolve_in(
    files: &dyn FileSystemPort,
    workspace_root: &Path,
    requested: &str,
) -> Result<ResolvedPath> {
    let requested_path = Path::new(requested);
    if requested_path.is_absolute()
        || requested_path.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(errors::invalid("File path must stay within the workspace"));
    }
    let root = files
        .canonicalize(workspace_root)
        .map_err(errors::workspace_root)?;
    let target = files
        .canonicalize(&root.join(requested_path))
        .map_err(errors::io)?;
    contained_path(&root, target)
}

/// The text of the file at `path`, with the refusals of a file the editor cannot show.
pub(super) fn read_disk_from(files: &dyn FileSystemPort, path: &Path) -> Result<SharedText> {
    files
        .read_text(path, soyeht_protocol::limits::EDITOR_HISTORY_BYTES)
        .map(SharedText::from)
        .map_err(|error| {
            match error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<TextRefusal>())
            {
                Some(TextRefusal::NotText) => errors::file_not_text(error.to_string()),
                Some(TextRefusal::TooLarge) => errors::file_too_large(error.to_string()),
                None if error.kind() == io::ErrorKind::InvalidData => {
                    errors::invalid(error.to_string())
                }
                None => errors::io(error),
            }
        })
}

fn creation_error(error: io::Error) -> errors::Error {
    if matches!(
        error.kind(),
        io::ErrorKind::AlreadyExists
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::PermissionDenied
    ) {
        errors::invalid(error.to_string())
    } else {
        errors::io(error)
    }
}

/// The text the clients edit: the draft, else what is on the disk.
pub(super) fn text_of(file: &EditorFile) -> &SharedText {
    file.draft_text.as_ref().unwrap_or(&file.disk_text)
}

pub(super) fn autosave_ms() -> i64 {
    i64::try_from(soyeht_protocol::limits::EDITOR_AUTOSAVE_MS).unwrap_or(i64::MAX)
}

fn contained_path(root: &Path, target: PathBuf) -> Result<ResolvedPath> {
    if target == root || !target.starts_with(root) {
        return Err(errors::invalid("File path escapes the workspace"));
    }
    let relative = target
        .strip_prefix(root)
        .map_err(|_| errors::invalid("File path escapes the workspace"))
        .and_then(super::checked_wire_path)?;
    Ok(ResolvedPath {
        canonical: target,
        relative,
    })
}

fn prepared_text(
    current: &EditorFile,
    mut buffer: TextBuffer,
    replay: Replay,
    history: HistoryChange,
    author: FileAuthor,
    now_ms: i64,
) -> Result<PreparedEdit> {
    let next_text = buffer.settle();
    if next_text.len() > soyeht_protocol::limits::EDITOR_HISTORY_BYTES {
        return Err(errors::invalid("Edited file exceeds the editor size limit"));
    }
    let mut file = current.clone();
    if let Some(disk) = file.conflict_text.take() {
        file.disk_text = disk;
    }
    file.revision = file
        .revision
        .checked_add(1)
        .ok_or_else(|| errors::internal("File revision exhausted"))?;
    file.draft_text = Some(next_text);
    file.draft_author = Some(author);
    file.updated_ms = now_ms;
    Ok(PreparedEdit {
        file,
        changed_lines: changed_lines(&replay.applied),
        buffer,
        applied: replay.applied,
        history,
        cursor: replay.cursor,
    })
}

fn changed_lines(applied: &[Vec<AppliedEdit>]) -> Vec<u32> {
    let mut lines = BTreeSet::new();
    for edit in applied.iter().flatten() {
        let end = edit.old_end_line.max(edit.new_end_line);
        for line in edit.start_line..=end {
            if lines.len() >= soyeht_protocol::limits::EDITOR_VIEWPORT_LINES {
                return lines.into_iter().collect();
            }
            if let Ok(line) = u32::try_from(line) {
                lines.insert(line);
            }
        }
    }
    lines.into_iter().collect()
}

#[cfg(test)]
mod tests;
