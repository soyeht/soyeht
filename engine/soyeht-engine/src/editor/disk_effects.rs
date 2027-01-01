//! The editor's autosave and disk watch, run off the Core lock (ADR 0079, ADR 0097).
//!
//! A save reads the file, writes a temporary file, flushes it, renames it over the target and
//! flushes the directory; the watch reads every watched file again. On a busy disk each of
//! those takes milliseconds to seconds, and the tick used to do them with the lock held, so
//! every request and the terminal output waited. Now the tick copies the inputs, a background
//! job (`Core::spawn_background` on a thread of its own) does the disk work, and the result is applied under the
//! lock on a later tick, against whatever the file has become meanwhile.
//!
//! One job per file runs at a time (the save and the watch share it), so two writes of one
//! file never overlap and a watch never reads half of a save. Requests that move or delete a
//! file wait for its job first, and a file closed while its job runs is finished from its
//! stored row.

use super::save_failure::{self, ReadOnly};
use super::{
    Effect, Failure,
    persistence::{next_revision, stored_version},
    service::{FileSystemPort, Service, read_disk_from, resolve_in},
    syntax_trees,
};
use crate::{core::Core, errors, errors::Result, model, offload::Done, tick_due::Next};
use soyeht_platform::log::Line;
use soyeht_protocol::{
    EditorSaveFailure, FileAuthor, FileSaveFailedEvent, event, shared_text::SharedText,
};
use soyeht_store::editor::EditorFile;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// How long a request that moves or deletes a file waits for the job working on it.
pub(super) const SETTLE_WAIT: Duration = Duration::from_millis(1500);

/// What a background disk job found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DiskResult {
    /// This draft is on the disk.
    Written(SharedText),
    /// The disk holds this text, which the editor did not know.
    Changed(SharedText),
    /// The disk holds what the editor knew, and there was nothing to write.
    Unchanged,
}

/// What a result is judged by: the parts of a file that say it is still the one the job saw.
/// The disk text changes only with `disk_revision`, or when a conflict is resolved, which
/// `conflicted` shows.
#[derive(Debug, PartialEq, Eq)]
struct Basis {
    relative_path: String,
    disk_revision: u64,
    conflicted: bool,
}

impl Basis {
    fn of(file: &EditorFile) -> Self {
        Self {
            relative_path: file.relative_path.clone(),
            disk_revision: file.disk_revision,
            conflicted: file.conflict_text.is_some(),
        }
    }
}

/// The file as a job was given it, without its texts.
pub(super) struct Snapshot {
    revision: u64,
    basis: Basis,
    /// Who wrote the draft a save carries.
    author: Option<FileAuthor>,
    /// The folder of the workspace, which may be closed, and so gone from the store, by then.
    workspace_root: PathBuf,
    save_generation: i64,
}

/// The inputs of one disk job, copied under the lock. It reaches the disk and nothing else.
pub(super) struct DiskJob {
    files: Arc<dyn FileSystemPort>,
    workspace_root: PathBuf,
    relative_path: String,
    /// The text the editor believes the disk holds.
    known: SharedText,
    /// The text to write once the disk still holds `known`; a watch has none.
    draft: Option<SharedText>,
    /// The person asked to save: a file gone from the disk is created again, empty, and
    /// then written.
    recreate: bool,
}

impl DiskJob {
    /// The job for `effect` on `file`, with what it will be judged by. `None` when there is
    /// nothing to do: a save needs a draft that is not in conflict.
    fn new(
        files: Arc<dyn FileSystemPort>,
        workspace_root: PathBuf,
        file: &EditorFile,
        effect: Effect,
        recreate: bool,
        save_generation: i64,
    ) -> Option<(Self, Snapshot)> {
        let draft = match effect {
            Effect::Save if file.conflict_text.is_none() => Some(file.draft_text.clone()?),
            Effect::Save => return None,
            Effect::Watch => None,
        };
        let known = file.conflict_text.as_ref().unwrap_or(&file.disk_text);
        let snapshot = Snapshot {
            revision: file.revision,
            basis: Basis::of(file),
            author: file.draft_author.clone(),
            workspace_root: workspace_root.clone(),
            save_generation,
        };
        let job = Self {
            files,
            workspace_root,
            relative_path: file.relative_path.clone(),
            known: known.clone(),
            draft,
            recreate,
        };
        Some((job, snapshot))
    }

    pub(super) fn run(self) -> Result<DiskResult> {
        let found =
            resolve_in(&*self.files, &self.workspace_root, &self.relative_path).and_then(|path| {
                // The usual answer is that nothing changed, and it is given without reading the
                // file into memory. Any other answer, an error included, comes from reading it.
                if matches!(
                    self.files.text_matches(&path.canonical, &self.known),
                    Ok(true)
                ) {
                    return Ok((path, None));
                }
                read_disk_from(&*self.files, &path.canonical).map(|disk| (path, Some(disk)))
            });
        let (path, disk) = match found {
            Ok(found) => found,
            // The person asked to save a file that is gone: it is created again with the draft.
            Err(error)
                if self.recreate && self.draft.is_some() && save_failure::is_missing(&error) =>
            {
                return self.recreated();
            }
            Err(error) => return Err(error),
        };
        if let Some(disk) = disk.filter(|disk| *disk != self.known) {
            return Ok(DiskResult::Changed(disk));
        }
        let Some(draft) = self.draft else {
            return Ok(DiskResult::Unchanged);
        };
        // The person's own save does not replace a file its owner made read-only.
        let written = self
            .files
            .write_text_if_unchanged(&path.canonical, &self.known, &draft, ReadOnly::Refuse)
            .map_err(errors::io)?;
        if written {
            Ok(DiskResult::Written(draft))
        } else {
            // The file changed between the read and the write: report what it holds now.
            read_disk_from(&*self.files, &path.canonical).map(DiskResult::Changed)
        }
    }

    /// The file is gone and the person asked to save it: it is created again holding the draft,
    /// in one step, so a write that fails or a crash leaves no file, never an empty one that
    /// the next save would take for a change made by someone else.
    fn recreated(self) -> Result<DiskResult> {
        let Some(draft) = self.draft.clone() else {
            return Ok(DiskResult::Unchanged);
        };
        let relative = Path::new(&self.relative_path);
        match self
            .files
            .create_text_if_absent(&self.workspace_root, relative, &draft)
        {
            Ok(_) => Ok(DiskResult::Written(draft)),
            // Another program made the file meanwhile: it is judged like any other save.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Self {
                recreate: false,
                ..self
            }
            .run(),
            Err(error) => Err(errors::io(error)),
        }
    }
}

impl Service {
    /// The log lines the applied jobs produced since the last call.
    pub(super) fn take_records(&mut self) -> Vec<Line> {
        std::mem::take(&mut self.records)
    }
}

const JOB_PREFIX: &str = "editor.disk:";
const CLOSE_PREFIX: &str = "editor.close:";

pub(super) fn job_key(file_id: &str) -> String {
    format!("{JOB_PREFIX}{file_id}")
}

/// The key of the job that saves what a closed tab had left.
fn close_key(file_id: &str) -> String {
    format!("{CLOSE_PREFIX}{file_id}")
}

impl Core {
    pub fn advance_editor(&mut self) -> Result<()> {
        for line in self.advance_editor_effects() {
            line.emit();
        }
        Ok(())
    }

    /// Starts the autosaves and disk checks that are due and returns the log records of the ones
    /// that finished. A failing effect backs off (see `schedule`), so a file that stays
    /// unreadable is retried less and less often and logged only at attempts 1, 2, 4, 8 and so
    /// on. A file whose job is still running stays due and is looked at again on the next tick.
    pub(super) fn advance_editor_effects(&mut self) -> Vec<Line> {
        let now = self.now_ms();
        if !self.hooks.pause_editor_autosave() {
            for file_id in self.editor.due_saves(now) {
                self.start_disk_job(&file_id, Effect::Save, now);
            }
        }
        for file_id in self.editor.due_watches(now) {
            self.start_disk_job(&file_id, Effect::Watch, now);
        }
        syntax_trees::advance(self);
        self.editor.take_records()
    }

    fn disk_job_active(&self, file_id: &str) -> bool {
        self.background.is_active(&job_key(file_id))
            || self.background.is_active(&close_key(file_id))
    }

    /// When the tick must start the autosaves, disk checks and parses again. A file whose job runs
    /// is looked at when the job ends, which kicks the tick.
    pub(crate) fn editor_due(&self, next: &mut Next, now: i64) {
        let saves = !self.hooks.pause_editor_autosave();
        for (file_id, due) in self.editor.due_times(saves) {
            if !self.disk_job_active(file_id) {
                next.at_ms(now, due);
            }
        }
        syntax_trees::next_due(self, next, now);
    }

    fn start_disk_job(&mut self, file_id: &str, effect: Effect, now: i64) {
        let key = job_key(file_id);
        if !self.background.accepts(&key) || self.disk_job_active(file_id) {
            return;
        }
        let prepared = self.prepare_disk_job(file_id, effect);
        if effect == Effect::Watch {
            self.editor.checked_watch(file_id, now);
        }
        let (job, snapshot) = match prepared {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return self.settle_disk_job(file_id, effect, Ok(())),
            Err(error) => return self.settle_disk_job(file_id, effect, Err(error)),
        };
        let applied = file_id.to_owned();
        self.background.run_alone(&key);
        let started = self.spawn_background(
            key,
            move || job.run(),
            move |core, result| {
                core.finish_disk_job(&applied, effect, &snapshot, result);
                Ok(())
            },
        );
        if let Err(error) = started {
            self.settle_disk_job(file_id, effect, Err(error));
        }
    }

    fn prepare_disk_job(
        &mut self,
        file_id: &str,
        effect: Effect,
    ) -> Result<Option<(DiskJob, Snapshot)>> {
        let recreate = effect == Effect::Save && self.editor.take_recreate(file_id);
        let save_generation = self.editor.save_generation(file_id);
        let workspace_id = self.editor.stored(file_id)?.workspace_id.clone();
        let root = self.workspace_root(&workspace_id)?;
        self.disk_job_for(
            root,
            self.editor.stored(file_id)?,
            effect,
            recreate,
            save_generation,
        )
    }

    /// The folder of workspace `id`. The disk watch makes a job for every open file four times a
    /// second, and the folder of a workspace never changes, so it is read from the database once.
    pub(crate) fn workspace_root(&mut self, id: &str) -> Result<PathBuf> {
        if let Some(root) = self.workspace_roots.get(id) {
            return Ok(root.clone());
        }
        let root = PathBuf::from(model::workspace(&self.store, id)?.path);
        self.workspace_roots.insert(id.to_owned(), root.clone());
        Ok(root)
    }

    fn disk_job_for(
        &self,
        root: PathBuf,
        file: &EditorFile,
        effect: Effect,
        recreate: bool,
        save_generation: i64,
    ) -> Result<Option<(DiskJob, Snapshot)>> {
        Ok(DiskJob::new(
            Arc::clone(&self.editor.files),
            root,
            file,
            effect,
            recreate,
            save_generation,
        ))
    }

    /// Starts the save of a pending draft of a file that is about to close or be deleted, so the
    /// request keeps the autosave promise without waiting for the disk with the Core lock held.
    /// The draft is also in the database, and the job's result finishes the file whether or not
    /// its tab is still open (`finish_disk_job`). A conflict is left untouched, and a file whose
    /// job is running is left to that job. A request that needs the outcome waits for the job
    /// off the lock (`project_entry_request`).
    pub(super) fn start_pending_save(&mut self, file_id: &str) {
        let pending = self
            .editor
            .stored(file_id)
            .is_ok_and(|file| file.draft_text.is_some() && file.conflict_text.is_none());
        if pending && !self.hooks.pause_editor_autosave() {
            let now = self.now_ms();
            self.start_disk_job(file_id, Effect::Save, now);
        }
    }

    /// Whether an editor disk job is running for `(workspace_id, relative_path)`, open or closed.
    pub(crate) fn disk_job_running_for(
        &self,
        workspace_id: &str,
        relative_path: &str,
    ) -> Result<bool> {
        for (key, _) in self.background.alone_jobs() {
            if self
                .disk_job_place(key)?
                .is_some_and(|(workspace, relative)| {
                    workspace == workspace_id && relative == relative_path
                })
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The signals of the jobs working on a file at `path` or below it, for a request to wait on
    /// off the lock. The jobs are found by their keys, not through the open files: the job that
    /// saves a closed tab outlives its file's tab.
    pub(super) fn disk_job_signals_under(
        &self,
        workspace_id: &str,
        path: &str,
    ) -> Result<Vec<Arc<Done>>> {
        let prefix = format!("{path}/");
        let mut signals = Vec::new();
        for (key, done) in self.background.alone_jobs() {
            if self
                .disk_job_place(key)?
                .is_some_and(|(workspace, relative)| {
                    workspace == workspace_id && (relative == path || relative.starts_with(&prefix))
                })
            {
                signals.push(Arc::clone(done));
            }
        }
        Ok(signals)
    }

    fn disk_job_place(&self, key: &str) -> Result<Option<(String, String)>> {
        let Some(file_id) = key
            .strip_prefix(JOB_PREFIX)
            .or_else(|| key.strip_prefix(CLOSE_PREFIX))
        else {
            return Ok(None);
        };
        if let Ok(file) = self.editor.stored(file_id) {
            return Ok(Some((
                file.workspace_id.clone(),
                file.relative_path.clone(),
            )));
        }
        // Its tab is closed: the stored row has the place.
        Ok(self
            .store
            .editor_file(file_id)
            .map_err(errors::storage)?
            .map(|file| (file.workspace_id, file.relative_path)))
    }

    /// Refuses a request that moves or deletes the files at `path` while a job is working on
    /// one of them: a write that is renaming a file into the old place would recreate it.
    pub(super) fn refuse_while_saving(&self, workspace_id: &str, path: &str) -> Result<()> {
        if self.disk_job_signals_under(workspace_id, path)?.is_empty() {
            return Ok(());
        }
        Err(errors::stale_version("The file is being saved"))
    }

    fn finish_disk_job(
        &mut self,
        file_id: &str,
        effect: Effect,
        snapshot: &Snapshot,
        result: Result<DiskResult>,
    ) {
        let now = self.now_ms();
        let mut outcome =
            result.and_then(|result| self.apply_disk_result(file_id, snapshot, result, now));
        if !self.editor.is_open(file_id) {
            // The tab closed while the job ran: whatever it found, finish the file from its row.
            outcome =
                outcome.and(self.finish_closed_file(file_id, snapshot.workspace_root.clone()));
        }
        if outcome.is_err()
            && effect == Effect::Save
            && snapshot.save_generation < self.editor.save_generation(file_id)
        {
            return;
        }
        self.settle_disk_job(file_id, effect, outcome);
    }

    fn settle_disk_job(&mut self, file_id: &str, effect: Effect, outcome: Result<()>) {
        let line = self.settle_editor_effect(file_id, effect, self.now_ms(), outcome);
        self.editor.records.extend(line);
    }

    fn settle_editor_effect(
        &mut self,
        file_id: &str,
        effect: Effect,
        now: i64,
        outcome: Result<()>,
    ) -> Option<Line> {
        match outcome {
            Ok(()) => self
                .editor
                .effect_succeeded(file_id, effect)
                .map(|attempts| {
                    Line::new("engine.editor_effect_recovered")
                        .field("action", effect.name())
                        .field("fileId", file_id)
                        .field("attempts", attempts)
                }),
            Err(error) => {
                // Only the class of the failure: an error's text can carry paths.
                let kind = soyeht_platform::log::Failure::failure_kind(&error);
                let reason = save_failure::classify(&error);
                let failure =
                    self.editor
                        .effect_failed(file_id, effect, &kind, reason.clone(), now)?;
                // The streak says when: the first failure and each change of kind, not each retry.
                if effect == Effect::Save && failure.report {
                    self.announce_save_failure(file_id, reason);
                }
                failure
                    .report
                    .then(|| failure_line(effect, file_id, kind, failure))
            }
        }
    }

    /// Tells the clients why the file's save failed. The state is also on the file's document
    /// (`file.read`), so a client that connects later learns it.
    fn announce_save_failure(&self, file_id: &str, reason: EditorSaveFailure) {
        let params = FileSaveFailedEvent {
            file_id: file_id.to_owned(),
            reason,
        };
        let sent = serde_json::to_value(params)
            .map_err(|_| errors::internal("File save failure serialization failed"))
            .and_then(|params| self.transient_event(event::FILE_SAVE_FAILED, params));
        if let Err(error) = sent {
            soyeht_platform::log::failure("engine.editor_save_failure_not_sent", &error);
        }
    }

    /// Applies what a disk job found to the file as it is now. `snapshot` is the file as the
    /// job was given it; the person may have typed since, the file may have moved, and its tab
    /// may have closed.
    pub(super) fn apply_disk_result(
        &mut self,
        file_id: &str,
        snapshot: &Snapshot,
        result: DiskResult,
        now: i64,
    ) -> Result<()> {
        if result == DiskResult::Unchanged {
            return Ok(());
        }
        let current = if self.editor.is_open(file_id) {
            self.editor.stored(file_id)?.clone()
        } else {
            // The tab closed while the job ran: the stored row has the draft as it was left.
            match self.store.editor_file(file_id).map_err(errors::storage)? {
                Some(file) => file,
                None => return Ok(()),
            }
        };
        self.judge(snapshot, current, result, now)
    }

    /// A tab that closed while its job ran could not save the text typed after the job began.
    /// Now that the job is applied, save what is left in a job of its own, as closing a tab
    /// promises, and apply it like any other result.
    fn finish_closed_file(&mut self, file_id: &str, root: PathBuf) -> Result<()> {
        let Some(file) = self.store.editor_file(file_id).map_err(errors::storage)? else {
            return Ok(());
        };
        if self.hooks.pause_editor_autosave() {
            return Ok(());
        }
        let Some((job, snapshot)) = self.disk_job_for(root, &file, Effect::Save, false, 0)? else {
            return Ok(());
        };
        // Not the key of the job that just ended: that one is released after this apply.
        let key = if self.background.is_active(&job_key(file_id)) {
            close_key(file_id)
        } else {
            job_key(file_id)
        };
        self.background.run_alone(&key);
        let applied = file_id.to_owned();
        let next_root = snapshot.workspace_root.clone();
        self.spawn_background(
            key,
            move || job.run(),
            move |core, result| {
                let now = core.now_ms();
                core.apply_disk_result(&applied, &snapshot, result?, now)?;
                if !core.editor.is_open(&applied) {
                    core.finish_closed_file(&applied, next_root)?;
                }
                Ok(())
            },
        )
    }

    fn judge(
        &mut self,
        snapshot: &Snapshot,
        mut current: EditorFile,
        result: DiskResult,
        now: i64,
    ) -> Result<()> {
        if snapshot.basis != Basis::of(&current) {
            if let DiskResult::Written(text) = result
                && current.relative_path == snapshot.basis.relative_path
                && !snapshot.basis.conflicted
                && current.disk_revision == snapshot.basis.disk_revision.saturating_add(1)
                && current.conflict_text.as_deref() == Some(&*text)
            {
                current.conflict_text = None;
                return self.record_written(snapshot, text, current, now);
            }
            // The file moved on since the job ran (moved, reverted, reopened): what the job
            // saw is no longer current, and the next attempt checks again.
            return Ok(());
        }
        match result {
            DiskResult::Unchanged => Ok(()),
            DiskResult::Written(text) => self.record_written(snapshot, text, current, now),
            DiskResult::Changed(disk) => self.apply_disk_change(current, disk, now),
        }
    }

    /// `written` is on the disk. The version is that text at the revision written. A draft the
    /// person typed while the write ran stays dirty and is saved next.
    fn record_written(
        &mut self,
        snapshot: &Snapshot,
        written: SharedText,
        mut file: EditorFile,
        now: i64,
    ) -> Result<()> {
        let author = snapshot
            .author
            .clone()
            .ok_or_else(|| errors::internal("Written editor save has no author"))?;
        let current_revision = std::mem::replace(&mut file.revision, snapshot.revision);
        let version = stored_version(&file, written.clone(), author.clone(), self.timestamp());
        file.revision = current_revision;
        file.disk_revision = next_revision(file.disk_revision)?;
        file.disk_text = written.clone();
        file.updated_ms = now;
        if file.draft_text.as_deref() == Some(&*written) {
            file.draft_text = None;
            file.draft_author = None;
        }
        self.persist_saved(file, version, author)
    }
}

fn failure_line(effect: Effect, file_id: &str, kind: String, failure: Failure) -> Line {
    Line::new("engine.editor_effect_failed")
        .field("action", effect.name())
        .field("fileId", file_id)
        .field("kind", kind)
        .field("attempts", failure.attempts)
        .field("retryInMs", failure.retry_in_ms)
}

#[cfg(test)]
mod tests;
