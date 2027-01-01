//! The part of the replica that is the writing panes': a document opens in a pane whose text is
//! a file of the editor's replica, the lists of the sections, and what the person does in a text.
//! The rules are in `crate::writing`; this is where they meet the panes and the editor's files.

use super::{Effect, State, problem};
use crate::{
    editor::EditorEvent,
    pane_close::Closing,
    writing::{
        Command, WritingEvent, document, rules,
        screenplay::{self, Advance},
    },
};
use serde_json::Value;
use soyeht_protocol::{
    FileDocument, FileOpenResult, PaneMode, ScreenplayElementKind, WritingChangedEvent,
    WritingDocument, WritingFormatKind, WritingKind, WritingSection, WritingSlide,
};
use std::time::Instant;

/// What the button that opens an agent beside a document does now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Companion {
    /// The document has its agent already: this pane takes the keyboard.
    Focus(String),
    /// One is on its way, and a second request would open a second agent.
    Wait,
    /// No agent is ready to open.
    NoAgent,
    /// Open an agent running `harness`.
    Open { harness: String },
}

impl State {
    /// The kind of the document a writing pane shows.
    pub fn writing_kind(&self, pane_id: &str) -> Option<WritingKind> {
        self.pane(pane_id)
            .filter(|pane| pane.mode == PaneMode::Writing)
            .and_then(|pane| pane.writing_kind.clone())
    }

    /// The slides of a presentation pane, as the engine last split them.
    pub fn writing_slides(&self, pane_id: &str) -> Vec<WritingSlide> {
        self.writings
            .of_pane(pane_id)
            .and_then(|document| document.slides())
            .map(<[_]>::to_vec)
            .unwrap_or_default()
    }

    /// What opening an agent beside the document `pane_id` does: one agent is a document's
    /// companion, and one request is enough while it is on its way. When no agent can start,
    /// the person is told so.
    pub fn companion_step(&mut self, pane_id: &str) -> Companion {
        if let Some(agent) = self.companion_of(pane_id) {
            return Companion::Focus(agent);
        }
        if self.split_pending(pane_id) {
            return Companion::Wait;
        }
        let Some(harness) = self.default_harness() else {
            self.report(
                problem::kind::COMPANION_UNAVAILABLE,
                "No agent is ready to open beside this document. Check Preferences.",
            );
            return Companion::NoAgent;
        };
        Companion::Open { harness }
    }

    /// What the close button of a text or a screenplay does: the pane closes at once, or asks
    /// first when the document has edits not saved.
    pub fn writing_closing(&self, pane_id: &str) -> Closing {
        let Some(file) = self.editors.file_of_pane(pane_id) else {
            return Closing::Immediately;
        };
        let name = rules::file_name(Some(&file.doc.path), pane_id);
        rules::closing(&name, file.doc.dirty || file.has_unsent())
    }

    pub(super) fn writing_event(&mut self, event: WritingEvent) -> Vec<Effect> {
        match event {
            WritingEvent::Opened(opened) => {
                let opened = *opened;
                if self.closed.contains(&opened.pane.pane_id) {
                    self.writings.clear_creating(
                        &opened.document.file.workspace_id,
                        &opened.document.section,
                    );
                    return Vec::new();
                }
                let mut effects = self.upsert_pane(opened.pane.clone());
                effects.extend(self.focus_document(&opened.pane));
                let file = FileOpenResult {
                    file: opened.document.file.clone(),
                    pane: opened.pane,
                    viewport: opened.viewport,
                };
                effects.extend(
                    self.editors
                        .apply(EditorEvent::Opened(Box::new(file)), &self.panes),
                );
                self.writings.insert(opened.document);
                effects
            }
            WritingEvent::Formatted(file) => self.editors.file_changed(file),
            WritingEvent::Structure(structure) => {
                // The lines are the elements the engine named only if the text it read is the
                // text now: the revision it settled at, and nothing typed since.
                let settled = self
                    .editors
                    .file(&structure.document.file.file_id)
                    .filter(|file| {
                        let rev = &structure.document.file.revision;
                        !file.has_unsent()
                            && file.doc.revision == *rev
                            && file.page.as_ref().is_some_and(|page| page.revision == *rev)
                    });
                let text = settled.and_then(|file| file.whole_text());
                self.writings
                    .structured(*structure, settled.is_some(), text.as_deref());
                Vec::new()
            }
            other => {
                self.writings.apply(other);
                Vec::new()
            }
        }
    }

    /// A pane was created with its document, by another client or by the CLI: the file's first
    /// page is read.
    pub(super) fn document_created(
        &mut self,
        file: Option<FileDocument>,
        document: Option<WritingDocument>,
    ) -> Vec<Effect> {
        let (Some(file), Some(document)) = (file, document) else {
            return Vec::new();
        };
        self.writings.insert(document);
        self.editors.adopt_file(file)
    }

    /// The engine changed a document (a format, a change an agent made): its text is read again
    /// when this replica is behind.
    pub(super) fn writing_changed(&mut self, params: Value) -> serde_json::Result<Vec<Effect>> {
        let event: WritingChangedEvent = serde_json::from_value(params)?;
        self.writings
            .sidecar_changed(&event.file_id, &event.sidecar_revision);
        Ok(self.editors.changed_to(&event.file_id, &event.revision))
    }

    /// Asks for the first page of a section's documents, or the next page when `more`.
    pub fn writing_list(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        more: bool,
    ) -> Vec<Effect> {
        self.writings.list(workspace_id, section, more)
    }

    /// Makes the document the new-document form describes; nothing is asked while its title is
    /// blank or a document is already being made.
    pub fn writing_create(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        draft: &rules::DocumentDraft,
    ) -> Vec<Effect> {
        let creating = self
            .writings
            .section(workspace_id, section)
            .is_some_and(|list| list.creating);
        match draft.submission(creating) {
            Some(submission) => {
                self.pending.document_open = Some(self.pending.moves);
                self.writings.create(workspace_id, section, submission)
            }
            None => Vec::new(),
        }
    }

    /// Opens the document at `path` of a section in a pane.
    pub fn writing_open(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        path: &str,
    ) -> Vec<Effect> {
        self.pending.document_open = Some(self.pending.moves);
        vec![Effect::Send(crate::Command::Writing(Command::Open {
            workspace_id: workspace_id.to_owned(),
            path: path.to_owned(),
            kind: rules::kind(section),
        }))]
    }

    /// What is due as time passes: the count of the documents whose text changed.
    pub fn writing_tick(&mut self, now: Instant) -> Vec<Effect> {
        self.writings.counts_due(&self.editors, now)
    }

    /// The person typed in the text field of a writing pane: `text` is what it holds and
    /// `selection` the bytes it has selected (anchor and head).
    pub fn writing_retype(
        &mut self,
        pane_id: &str,
        text: &str,
        selection: (usize, usize),
    ) -> Result<Vec<Effect>, &'static str> {
        let Some(file) = self.editors.file_of_pane_mut(pane_id) else {
            return Ok(Vec::new());
        };
        let typed = file.retype(text, selection);
        self.editors.heed_typing(pane_id);
        let effects = typed?;
        // The lines of a screenplay keep the element they had while the engine is not asked.
        self.writings.follow(pane_id, text);
        Ok(effects)
    }

    /// Undoes or redoes a writing document's edit through the engine.
    pub fn writing_replay(&mut self, pane_id: &str, redo: bool) -> Vec<Effect> {
        let effects = self
            .editors
            .file_of_pane_mut(pane_id)
            .map(|file| file.replay_writing(redo))
            .unwrap_or_default();
        self.editors.heed_typing(pane_id);
        effects
    }

    /// A key was pressed in a writing pane that takes none (`EditorFile::takes_keys`).
    pub fn writing_key_refused(&mut self, pane_id: &str) -> Vec<Effect> {
        self.editors
            .file_of_pane_mut(pane_id)
            .map(|file| file.key_refused())
            .unwrap_or_default()
    }

    /// What Return (or Tab) does in the text of a screenplay pane, which the field holds as
    /// `text`, with the caret at byte `cursor`: the edit, and the element that starts on the
    /// line the caret is on after it.
    pub fn screenplay_advance(
        &self,
        pane_id: &str,
        text: &str,
        cursor: usize,
        tab: bool,
    ) -> Option<(Advance, ScreenplayElementKind)> {
        let line = document::line_at(text, cursor)?;
        let kind = self
            .writings
            .kind_at(pane_id, line)
            .unwrap_or(ScreenplayElementKind::Action);
        let edit = screenplay::advance_edit(text, cursor, &kind, tab)?;
        Some((edit, screenplay::next_kind(&kind, tab)))
    }

    /// The line of a screenplay pane that the caret (byte `cursor` of `text`) is on has just
    /// been made the element `kind`, which the engine is asked about again once the edit has
    /// reached it.
    pub fn screenplay_assume(
        &mut self,
        pane_id: &str,
        text: &str,
        cursor: usize,
        kind: ScreenplayElementKind,
    ) {
        let line = document::line_at(text, cursor).unwrap_or(0);
        self.writings.assume(pane_id, line, kind);
    }

    /// What the field of a writing pane must load to show the page: the text of the page and
    /// whether the caret moved, when the field holds another text (`held`) or the caret moved.
    /// Locally assumed screenplay kinds are dropped.
    pub fn writing_page_to_load(&mut self, pane_id: &str, held: &str) -> Option<(String, bool)> {
        let file = self.editors.file_of_pane_mut(pane_id)?;
        let text = file.whole_text()?;
        let moved = file.take_reveal();
        if held == text && !moved {
            return None;
        }
        self.writings.replace(pane_id, &text);
        Some((text, moved))
    }

    /// Formats the selected text of a writing pane, which the field holds as `text`.
    pub fn writing_format(
        &mut self,
        pane_id: &str,
        kind: WritingFormatKind,
        text: &str,
        selection: (usize, usize),
    ) -> Vec<Effect> {
        if selection.0 == selection.1 {
            return Vec::new();
        }
        let range = document::range_of(text, 0, selection.0, selection.1);
        self.editors
            .file_of_pane_mut(pane_id)
            .map(|file| file.format(range, kind))
            .unwrap_or_default()
    }

    /// The agent to open beside a document: the one the person prefers when it can start, else
    /// the one that was ready most recently, else any that can start.
    pub fn default_harness(&self) -> Option<String> {
        let preferred = self.preferences().preferred_harness.as_deref();
        crate::harness_picker::default_harness(self.harnesses(), None, preferred)
            .or_else(|| self.harnesses().iter().find(|harness| harness.available))
            .map(|harness| harness.id.clone())
    }

    /// The agent that is the companion of a document, when it has one.
    pub fn companion_of(&self, pane_id: &str) -> Option<String> {
        let workspace_id = self.pane(pane_id)?.workspace_id.clone();
        let tree = self.layout(&workspace_id, |_| true)?;
        crate::layout::companion_of(&tree, pane_id).map(|companion| companion.agent_pane_id.clone())
    }

    /// Whether a split (or companion agent) is already being opened beside `pane_id`: the engine
    /// has not answered yet, and a second request would open a second pane.
    pub fn split_pending(&self, pane_id: &str) -> bool {
        self.expected.iter().any(|expected| {
            expected
                .split
                .as_ref()
                .is_some_and(|(anchor, _)| anchor == pane_id)
        })
    }

    /// Closes a writing pane once its edits have reached the engine, which keeps the draft.
    pub(super) fn writing_close(&mut self, pane_id: &str) -> Vec<Effect> {
        match self.editors.file_of_pane_mut(pane_id) {
            Some(file) => file.close(),
            None => vec![Effect::Send(crate::Command::ClosePane {
                pane_id: pane_id.to_owned(),
            })],
        }
    }

    /// Whether the pane is a writing pane, which closes after its edits have reached the engine.
    pub(super) fn is_writing(&self, pane_id: &str) -> bool {
        self.pane(pane_id)
            .is_some_and(|pane| pane.mode == PaneMode::Writing)
    }
}
