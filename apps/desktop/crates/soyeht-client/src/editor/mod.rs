//! The client's replica of the editor: the open files with their pages and carets, the tabs of
//! each workspace, and the project tree. It is a plain value that applies what the engine says and
//! what the person does, and answers with the commands to send, so every rule here is testable
//! without a window or a connection.
//!
//! The engine keeps the files, their history and their drafts; the replica holds only the page of
//! lines in view (`viewport`), so a file of any size costs the same.

pub(crate) mod close_rule;
pub(crate) mod commands;
pub mod editing;
mod file;
pub mod gutter;
pub mod keys;
mod load;
mod notifications;
pub mod page;
mod quit;
pub mod refusal;
pub mod save_status;
pub mod selection;
pub mod tabs;
pub mod text;
pub mod tree;
mod trees;
mod viewport;
mod workspace_close;
mod write_queue;

pub use commands::{Because, EditorCommand, EditorEvent, Failure, PageRequest, Unsent};
use file::Action;
pub use file::{ConflictView, DiskView, EditorFile, Paused, Shown};
pub use load::PaneLoad;
pub use trees::ProjectTrees;
pub use viewport::PAGE_LINES;

use crate::{Effect, snapshot::offers};
use selection::{Motion, Selection};
use serde_json::Value;
use soyeht_protocol::{
    EditorTab, EngineCapability, FileDocument, Pane, PaneMode, TextPosition, Workspace,
    limits::EDITOR_EDIT_BYTES,
};
use std::collections::{HashMap, HashSet};

/// Whether revision `a` is at least as new as `b`: revisions are decimal numbers.
pub(crate) fn at_least(a: &str, b: &str) -> bool {
    match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(a), Ok(b)) => a >= b,
        _ => a == b,
    }
}

/// Whether one edit of `text` fits the engine's encoded edit limit.
/// Short texts cannot exceed it even if every byte escapes, so normal typing avoids encoding.
pub(crate) fn edit_fits(text: &str) -> bool {
    if text.len() <= EDITOR_EDIT_BYTES / 6 {
        return true;
    }
    if text.len() > EDITOR_EDIT_BYTES {
        return false;
    }
    serde_json::to_vec(text)
        .is_ok_and(|encoded| encoded.len().saturating_sub(2) <= EDITOR_EDIT_BYTES)
}

#[derive(Default)]
pub struct Editors {
    files: HashMap<String, EditorFile>,
    /// The engine's order of the tabs of each workspace.
    tabs: HashMap<String, Vec<EditorTab>>,
    /// The panes this client activated in each workspace, newest first.
    history: HashMap<String, Vec<String>>,
    /// The workspaces whose tabs were asked for on this connection.
    asked: HashSet<String>,
    /// Why the first page of an editor pane could not be had, by pane: the pane's load failed.
    failures: HashMap<String, String>,
    /// The file each workspace's editor last refused to open, until another opens or a tab is
    /// chosen.
    refusals: HashMap<String, refusal::Refusal>,
    attempts: load::Attempts,
    /// Where the caret goes when the file the person asked to open at a place is open: by
    /// workspace, the path asked for and the place.
    jumps: HashMap<String, (String, TextPosition)>,
    /// The workspaces the person closed while a document of theirs still had edits on their
    /// way: each closes once those edits have reached the engine (`workspace_close`).
    closing: HashSet<String>,
    /// The engine takes the person's choice in a conflict (`conflict-choice`).
    choice_offered: bool,
    pub trees: ProjectTrees,
}

fn editor_panes<'a>(panes: &'a [Pane], workspace_id: &'a str) -> impl Iterator<Item = &'a Pane> {
    panes
        .iter()
        .filter(move |pane| pane.mode == PaneMode::Editor && pane.workspace_id == workspace_id)
}

impl Editors {
    pub fn file_of_pane(&self, pane_id: &str) -> Option<&EditorFile> {
        self.files.values().find(|file| file.doc.pane_id == pane_id)
    }

    pub fn file_of_pane_mut(&mut self, pane_id: &str) -> Option<&mut EditorFile> {
        self.files
            .values_mut()
            .find(|file| file.doc.pane_id == pane_id)
    }

    pub fn file(&self, file_id: &str) -> Option<&EditorFile> {
        self.files.get(file_id)
    }

    /// Takes the capabilities of the engine's snapshot: without `conflict-choice` it ignores a
    /// choice, so none is offered.
    pub fn note_capabilities(&mut self, capabilities: &[Value]) {
        self.choice_offered = offers(capabilities, EngineCapability::ConflictChoice);
        for file in self.files.values_mut() {
            file.offer_choice(self.choice_offered);
        }
    }

    /// Whether the text on screen of any file may be about to be replaced.
    pub fn is_choosing(&self) -> bool {
        self.files.values().any(EditorFile::text_may_be_replaced)
    }

    /// A file the engine told of with its pane (a writing document made by another client):
    /// its first page is read.
    pub fn adopt_file(&mut self, doc: FileDocument) -> Vec<Effect> {
        if self.files.contains_key(&doc.file_id) {
            return Vec::new();
        }
        let mut file = EditorFile::new(doc, self.choice_offered);
        let effects = file.show(0, 0);
        self.files.insert(file.doc.file_id.clone(), file);
        effects
    }

    /// The engine changed a file the person did not edit here (a format): its page is read again.
    pub fn file_changed(&mut self, doc: FileDocument) -> Vec<Effect> {
        self.files
            .get_mut(&doc.file_id)
            .map(|file| file.formatted(doc))
            .unwrap_or_default()
    }

    /// A format did not come through: stop holding input for it.
    pub fn format_failed(&mut self, file_id: &str) -> Vec<Effect> {
        self.files
            .get_mut(file_id)
            .map_or_else(Vec::new, EditorFile::format_failed)
    }

    /// The engine says a file is at `revision`: when this replica is behind, its page is read
    /// again.
    pub fn changed_to(&mut self, file_id: &str, revision: &str) -> Vec<Effect> {
        match self.files.get_mut(file_id) {
            Some(file) if !at_least(&file.doc.revision, revision) => file.reload(),
            _ => Vec::new(),
        }
    }

    /// The tabs of a workspace in the engine's order. An editor pane the engine has not listed
    /// yet follows at the end.
    pub fn tab_list(&self, workspace_id: &str, panes: &[Pane]) -> Vec<EditorTab> {
        let mut tabs: Vec<EditorTab> = self
            .tabs
            .get(workspace_id)
            .into_iter()
            .flatten()
            .filter(|tab| editor_panes(panes, workspace_id).any(|pane| pane.pane_id == tab.pane_id))
            .cloned()
            .collect();
        for pane in editor_panes(panes, workspace_id) {
            if tabs.iter().all(|tab| tab.pane_id != pane.pane_id) {
                let file = self.file_of_pane(&pane.pane_id).map(|file| &file.doc);
                tabs.push(EditorTab {
                    pane_id: pane.pane_id.clone(),
                    file_id: file.map(|doc| doc.file_id.clone()).unwrap_or_default(),
                    path: file.map_or_else(|| pane.name.clone(), |doc| doc.path.clone()),
                    preview: false,
                    preview_revision: None,
                });
            }
        }
        tabs
    }

    fn tab_ids(&self, workspace_id: &str, panes: &[Pane]) -> Vec<String> {
        self.tab_list(workspace_id, panes)
            .into_iter()
            .map(|tab| tab.pane_id)
            .collect()
    }

    fn history_of(&self, workspace_id: &str) -> &[String] {
        self.history.get(workspace_id).map_or(&[], Vec::as_slice)
    }

    /// The editor pane a workspace shows: the selected one when it is a tab, else the one
    /// activated last.
    pub fn active_pane(
        &self,
        workspace_id: &str,
        selected: Option<&str>,
        panes: &[Pane],
    ) -> Option<String> {
        tabs::active(
            selected,
            &self.tab_ids(workspace_id, panes),
            self.history_of(workspace_id),
        )
    }

    /// Whether the layout draws `pane`: every editor pane of a workspace shares one slot, which
    /// shows the active tab.
    pub fn shows(&self, pane: &Pane, selected: Option<&str>, panes: &[Pane]) -> bool {
        pane.mode != PaneMode::Editor
            || self
                .active_pane(&pane.workspace_id, selected, panes)
                .is_none_or(|active| active == pane.pane_id)
    }

    /// Remembers that the person went to this pane.
    pub fn activated(&mut self, pane: &Pane) {
        if pane.mode != PaneMode::Editor {
            return;
        }
        let history = self.history.entry(pane.workspace_id.clone()).or_default();
        *history = tabs::recorded(&pane.pane_id, history);
        self.refusals.remove(&pane.workspace_id);
    }

    /// Forgets what the editor of a workspace said about a file it would not open.
    pub fn clear_refusal(&mut self, workspace_id: &str) {
        self.refusals.remove(workspace_id);
    }

    /// The file the editor of a workspace would not open as text, with what its pane says.
    pub fn refusal(&self, workspace_id: &str) -> Option<&refusal::Refusal> {
        self.refusals.get(workspace_id)
    }

    /// The tab after (or before) the active one.
    pub fn cycled(
        &self,
        workspace_id: &str,
        selected: Option<&str>,
        panes: &[Pane],
        forward: bool,
    ) -> Option<String> {
        let active = self.active_pane(workspace_id, selected, panes);
        tabs::cycled(
            active.as_deref(),
            &self.tab_ids(workspace_id, panes),
            forward,
        )
    }

    fn ask_tabs(&mut self, workspace_id: &str) -> Vec<Effect> {
        if !self.asked.insert(workspace_id.to_owned()) {
            return Vec::new();
        }
        let attempt = self.attempts.next_tabs(workspace_id);
        vec![Effect::Send(crate::Command::Editor(EditorCommand::Tabs {
            workspace_id: workspace_id.to_owned(),
            attempt,
        }))]
    }

    /// A pane arrived: an editor pane brings the tabs of its workspace, and its file when the
    /// engine listed it before the pane existed.
    pub fn pane_arrived(&mut self, pane: &Pane) -> Vec<Effect> {
        self.failures.remove(&pane.pane_id);
        // A file that opened, whoever asked (an agent or the CLI too), is what the editor shows.
        if pane.mode == PaneMode::Editor {
            self.refusals.remove(&pane.workspace_id);
        }
        self.fetch(pane, false)
    }

    /// A pane closed with its file. When text the engine lacks goes with it, without the
    /// person's word, the line that says so and any waiting close of its workspace is called off;
    /// when nothing was lost, a waiting close with nothing left to wait for finishes at once.
    pub fn pane_closed(&mut self, pane_id: &str) -> Vec<Effect> {
        let workspaces: Vec<String> = self
            .files
            .values()
            .filter(|file| file.doc.pane_id == pane_id)
            .map(|file| file.doc.workspace_id.clone())
            .collect();
        let lost = workspace_close::lost(
            self.files
                .values()
                .filter(|file| file.doc.pane_id == pane_id),
        );
        self.failures.remove(pane_id);
        let listed = self
            .tabs
            .values()
            .flatten()
            .filter(|tab| tab.pane_id == pane_id);
        for tab in listed {
            self.attempts.forget_file(&tab.file_id);
        }
        self.files.retain(|_, file| file.doc.pane_id != pane_id);
        for history in self.history.values_mut() {
            history.retain(|other| other != pane_id);
        }
        if let Some(lost) = lost {
            for workspace_id in workspaces {
                self.cancel_workspace_close(&workspace_id);
            }
            return vec![lost];
        }
        self.settled_workspace_closes()
    }

    /// A workspace closed with its tabs and its tree.
    pub fn workspace_closed(&mut self, workspace_id: &str) {
        self.tabs.remove(workspace_id);
        self.refusals.remove(workspace_id);
        self.history.remove(workspace_id);
        self.asked.remove(workspace_id);
        self.closing.remove(workspace_id);
        self.attempts.forget_workspace(workspace_id);
        self.trees.forget(workspace_id);
    }

    /// A fresh connection: the files the engine lists are read again, and the tabs and trees
    /// are asked for again, because the engine's watches belong to the connection.
    pub fn adopt(
        &mut self,
        docs: Vec<FileDocument>,
        panes: &[Pane],
        workspaces: &[Workspace],
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut known = std::mem::take(&mut self.files);
        for doc in docs {
            let file = match known.remove(&doc.file_id) {
                Some(mut file) => {
                    effects.extend(file.reconnect(doc));
                    file
                }
                None => {
                    let mut file = EditorFile::new(doc, self.choice_offered);
                    effects.extend(file.show(0, 0));
                    file
                }
            };
            self.files.insert(file.doc.file_id.clone(), file);
        }
        effects.extend(workspace_close::lost(known.values()));
        let open = |ws: &str| workspaces.iter().any(|w| w.workspace_id == ws);
        self.tabs.retain(|ws, _| open(ws));
        self.history.retain(|ws, _| open(ws));
        self.refusals.retain(|ws, _| open(ws));
        self.closing.retain(|ws| open(ws));
        self.asked.clear();
        self.failures.clear();
        self.jumps.clear();
        let workspaces: HashSet<&str> = panes
            .iter()
            .filter(|pane| pane.mode == PaneMode::Editor)
            .map(|pane| pane.workspace_id.as_str())
            .collect();
        for workspace in workspaces {
            effects.extend(self.ask_tabs(workspace));
        }
        effects.extend(self.trees.reconnect());
        self.pinned(effects)
    }

    #[cfg(test)]
    pub(crate) fn has_workspace_state(&self, ws: &str) -> (bool, bool, bool) {
        (
            self.tabs.contains_key(ws),
            self.history.contains_key(ws),
            self.refusals.contains_key(ws),
        )
    }

    /// Remembers that the file at `path` was asked for at `at`: its caret goes there once it is
    /// open. A later ask in the workspace replaces this one.
    pub fn jump_after_open(&mut self, workspace_id: &str, path: &str, at: TextPosition) {
        self.jumps
            .insert(workspace_id.to_owned(), (path.to_owned(), at));
    }

    /// The place `file` was asked for, taken: it is used once. A line past the end of the file is
    /// its last line; the column is clamped when the caret is placed.
    fn jumps_to(&mut self, file: &FileDocument) -> Option<TextPosition> {
        let (path, _) = self.jumps.get(&file.workspace_id)?;
        if *path != file.path {
            return None;
        }
        let (_, at) = self.jumps.remove(&file.workspace_id)?;
        Some(TextPosition {
            line: at.line.min(file.line_count.saturating_sub(1)),
            column: at.column,
        })
    }

    /// Something the engine told the replica.
    pub fn apply(&mut self, event: EditorEvent, panes: &[Pane]) -> Vec<Effect> {
        let mut effects = self.take(event, panes);
        effects.extend(self.conflicted_closes());
        self.pinned(effects)
    }

    fn take(&mut self, event: EditorEvent, panes: &[Pane]) -> Vec<Effect> {
        let live = |doc: &FileDocument| panes.iter().any(|pane| pane.pane_id == doc.pane_id);
        match event {
            EditorEvent::Opened(opened) => {
                self.refusals.remove(&opened.file.workspace_id);
                if !live(&opened.file) {
                    return Vec::new();
                }
                self.failures.remove(&opened.file.pane_id);
                let (jump, offered) = (self.jumps_to(&opened.file), self.choice_offered);
                let file = self
                    .files
                    .entry(opened.file.file_id.clone())
                    .or_insert_with(|| EditorFile::new(opened.file.clone(), offered));
                let mut effects = file.opened(&opened.file, &opened.viewport);
                if let Some(at) = jump {
                    effects.extend(file.place(Selection::caret(at)));
                }
                effects
            }
            EditorEvent::Page(read) => {
                if !live(&read.file) {
                    return Vec::new();
                }
                self.failures.remove(&read.file.pane_id);
                let offered = self.choice_offered;
                self.files
                    .entry(read.file.file_id.clone())
                    .or_insert_with(|| EditorFile::new(read.file.clone(), offered))
                    .install(&read, PAGE_LINES)
            }
            EditorEvent::Current { ask, read } => self
                .files
                .get_mut(&read.file.file_id)
                .map(|file| file.current(ask, &read))
                .unwrap_or_default(),
            EditorEvent::Disk { request, result } => self
                .files
                .get_mut(&request.file_id)
                .map(|file| file.disk_read(&request, &result))
                .unwrap_or_default(),
            EditorEvent::Written {
                file_id,
                key,
                result,
            } => self
                .files
                .get_mut(&file_id)
                .map(|file| file.written(&key, *result))
                .unwrap_or_default(),
            EditorEvent::Replayed { file_id, result } => self
                .files
                .get_mut(&file_id)
                .map(|file| file.replayed(*result))
                .unwrap_or_default(),
            EditorEvent::Kept {
                file_id,
                keep,
                file,
            } => self
                .files
                .get_mut(&file_id)
                .map(|held| held.kept(&keep, *file))
                .unwrap_or_default(),
            EditorEvent::Tabs { attempt, listed } => self.tabs_listed(attempt, listed, panes),
            EditorEvent::Listed { view, listing } => self.trees.listed(&listing, view),
            EditorEvent::Found {
                seq,
                file_id,
                result,
            } => self
                .files
                .get_mut(&file_id)
                .map(|file| file.found(seq, result))
                .unwrap_or_default(),
            EditorEvent::Failed(failure) => self.failed(failure, panes),
        }
    }

    /// The engine's order of a workspace's tabs; the files it lists for panes that exist and are
    /// not known yet are read. A pane the list leaves out has no file to wait for.
    fn set_tabs(
        &mut self,
        workspace_id: String,
        tabs: Vec<EditorTab>,
        panes: &[Pane],
    ) -> Vec<Effect> {
        let unknown: Vec<String> = tabs
            .iter()
            .filter(|tab| {
                !self.files.contains_key(&tab.file_id)
                    && panes.iter().any(|pane| pane.pane_id == tab.pane_id)
            })
            .map(|tab| tab.file_id.clone())
            .collect();
        self.tabs.insert(workspace_id.clone(), tabs);
        self.unlisted(&workspace_id, panes);
        unknown
            .iter()
            .flat_map(|id| self.read_unknown(id))
            .collect()
    }

    fn failed(&mut self, failure: Failure, panes: &[Pane]) -> Vec<Effect> {
        match failure {
            Failure::Write {
                file_id,
                send,
                why,
                reason,
            } => {
                let Some(file) = self.files.get_mut(&file_id) else {
                    return Vec::new();
                };
                let (ended, mut effects) = file.write_failed(send, &why, &reason);
                let pane_id = file.doc.pane_id.clone();
                // A close that waited for these edits is not made later, when the person is not
                // waiting for it any more; nor is one of a workspace, when a writing pane of it
                // gave edits up.
                effects.extend(ended.and_then(|ended| self.stop_close(&file_id, ended)));
                self.heed_typing(&pane_id);
                effects
            }
            Failure::Current {
                file_id,
                from_line,
                ask,
            } => self
                .files
                .get_mut(&file_id)
                .map(|file| file.current_failed(ask, from_line))
                .unwrap_or_default(),
            Failure::Replay(file_id) => self
                .files
                .get_mut(&file_id)
                .map(EditorFile::replay_failed)
                .unwrap_or_default(),
            Failure::Disk { request, reason } => {
                if let Some(file) = self.files.get_mut(&request.file_id) {
                    file.disk_failed(&request, reason);
                }
                Vec::new()
            }
            Failure::Choice { file_id, stale } => self
                .files
                .get_mut(&file_id)
                .map(|file| file.choice_failed(stale))
                .unwrap_or_default(),
            Failure::Read {
                file_id, attempt, ..
            } if self.attempts.read_superseded(&file_id, attempt) => Vec::new(),
            Failure::Tabs {
                workspace_id,
                attempt,
                ..
            } if self.attempts.tabs_superseded(&workspace_id, attempt) => Vec::new(),
            Failure::Read {
                file_id,
                from_line,
                reason,
                ..
            } => {
                let effects = self
                    .files
                    .get_mut(&file_id)
                    .map(|file| {
                        let mut effects = file.read_failed(from_line);
                        effects.extend(file.page_not_read(&reason));
                        effects
                    })
                    .unwrap_or_default();
                self.page_failed(&file_id, &reason, panes);
                effects
            }
            Failure::Tabs {
                workspace_id,
                reason,
                ..
            } => {
                self.tabs_failed(&workspace_id, &reason, panes);
                Vec::new()
            }
            Failure::List {
                workspace_id,
                path,
                view,
            } => self.trees.list_failed(&workspace_id, &path, view),
            Failure::Watch(workspace_id) => {
                self.trees.watch_failed(&workspace_id);
                Vec::new()
            }
            Failure::OpenFailed(workspace_id) => {
                self.refusals.remove(&workspace_id);
                self.jumps.remove(&workspace_id);
                Vec::new()
            }
            Failure::Refused {
                workspace_id,
                refusal,
            } => {
                self.jumps.remove(&workspace_id);
                self.refusals.insert(workspace_id, refusal);
                Vec::new()
            }
            Failure::Find {
                file_id,
                seq,
                reason,
            } => {
                if let Some(file) = self.files.get_mut(&file_id) {
                    file.find_failed(seq, reason);
                }
                Vec::new()
            }
        }
    }

    // What the person does in an editor pane.

    /// Whether the pane shows something else in place of its file's text: a refusal, or the
    /// disk text of a conflict.
    pub fn hides_text(&self, pane_id: &str) -> bool {
        self.file_of_pane(pane_id).is_some_and(|file| {
            file.disk_view().is_some() || self.refusals.contains_key(&file.doc.workspace_id)
        })
    }

    /// The file of `pane_id`, when no open refusal hides it.
    fn shown_file(&self, pane_id: &str) -> Option<&EditorFile> {
        self.file_of_pane(pane_id)
            .filter(|file| !self.refusals.contains_key(&file.doc.workspace_id))
    }

    fn shown_file_mut(&mut self, pane_id: &str) -> Option<&mut EditorFile> {
        let refusals = &self.refusals;
        self.files.values_mut().find(|file| {
            file.doc.pane_id == pane_id && !refusals.contains_key(&file.doc.workspace_id)
        })
    }

    /// Runs `act` on the file of `pane_id`.
    fn on_file(
        &mut self,
        pane_id: &str,
        act: impl FnOnce(&mut EditorFile) -> Vec<Effect>,
    ) -> Vec<Effect> {
        let Some(file) = self.shown_file_mut(pane_id) else {
            return Vec::new();
        };
        let effects = act(file);
        self.heed_typing(pane_id);
        self.pinned(effects)
    }

    /// Does `action` in the file of `pane_id`, or keeps it until the caret that is on its way has
    /// landed there.
    fn act(&mut self, pane_id: &str, action: Action) -> Vec<Effect> {
        self.on_file(pane_id, |file| file.act(action))
    }

    /// Types `text` over the selection: a character, a line break or a tab.
    pub fn insert(&mut self, pane_id: &str, text: &str) -> Vec<Effect> {
        self.act(pane_id, Action::Insert(text.to_owned()))
    }

    /// Backspace (`backward`) or Delete.
    pub fn delete(&mut self, pane_id: &str, backward: bool) -> Vec<Effect> {
        self.act(pane_id, Action::Delete { backward })
    }

    /// Backspace or Delete over the word before or after the caret; over a selection, or at the
    /// edge of a line, it is the plain key.
    pub fn delete_word(&mut self, pane_id: &str, backward: bool) -> Vec<Effect> {
        self.act(pane_id, Action::DeleteWord { backward })
    }

    /// Pastes `text` as it is, line breaks of any system made one. A paste the engine would
    /// refuse for its size is refused here, with the reason.
    pub fn paste(&mut self, pane_id: &str, text: &str) -> Result<Vec<Effect>, &'static str> {
        let Some(file) = self
            .file_of_pane(pane_id)
            .filter(|_| !self.hides_text(pane_id))
        else {
            return Ok(Vec::new());
        };
        // A file that breaks its lines with `\r\n` takes the paste's lines the same way.
        let ending = file.line_ending();
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace(page::LF, ending);
        if !edit_fits(&text) {
            return Err("The text is too large to paste into the editor.");
        }
        Ok(self.act(pane_id, Action::Paste(text)))
    }

    /// The selected text, for copying.
    pub fn copy(&self, pane_id: &str) -> Option<String> {
        self.shown_file(pane_id)?.selected_text()
    }

    /// The selected text, which Cut also deletes.
    pub fn cut(&mut self, pane_id: &str) -> (Option<String>, Vec<Effect>) {
        let text = self.copy(pane_id);
        let effects = if text.is_some() {
            self.delete(pane_id, true)
        } else {
            Vec::new()
        };
        (text, effects)
    }

    /// Moves the caret, or grows the selection when `extend`.
    pub fn motion(&mut self, pane_id: &str, motion: Motion, extend: bool) -> Vec<Effect> {
        self.act(pane_id, Action::Motion { motion, extend })
    }

    /// Selects the page: the part of the document that is loaded.
    pub fn select_all(&mut self, pane_id: &str) -> Vec<Effect> {
        self.act(pane_id, Action::SelectAll)
    }

    /// A click (or a drag, with `extend`) at `at`.
    pub fn click(&mut self, pane_id: &str, at: TextPosition, extend: bool) -> Vec<Effect> {
        self.act(pane_id, Action::Click { at, extend })
    }

    /// A double click selects the word at `at`; a triple click, its line.
    pub fn select_around(&mut self, pane_id: &str, at: &TextPosition, line: bool) -> Vec<Effect> {
        self.act(
            pane_id,
            Action::SelectAround {
                at: at.clone(),
                line,
            },
        )
    }

    pub fn save(&mut self, pane_id: &str) -> Vec<Effect> {
        self.act(pane_id, Action::Save)
    }

    pub fn replay(&mut self, pane_id: &str, redo: bool) -> Vec<Effect> {
        self.act(pane_id, Action::Replay { redo })
    }

    /// What the view shows: the first line and how many, so that the page that holds them is
    /// read in time.
    pub fn show(&mut self, pane_id: &str, first_line: u32, rows: u32) -> Vec<Effect> {
        self.on_file(pane_id, |file| file.show(first_line, rows))
    }
}

#[cfg(test)]
mod close_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod conflict_tests;
#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod edit_limit_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod held_choice_tests;
#[cfg(test)]
mod jump_tests;
#[cfg(test)]
mod late_keys_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod open_at_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod save_status_tests;
#[cfg(test)]
mod tab_tests;
#[cfg(test)]
mod tests;
