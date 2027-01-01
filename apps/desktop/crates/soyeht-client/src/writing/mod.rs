//! The client's replica of the writing documents: which documents the engine keeps in each
//! section of a workspace, and what is known of the ones open in panes. A document's text is a
//! file like any other, so it lives in the editor's replica (`editor`); what is kept here is what
//! only a writing document has: its kind and look, its word count, and the lists of the sections.
//!
//! The rules both clients share are `rules`, whose cases are `contracts/vectors/writing.json`;
//! `document` maps a text field's string to the page of lines the engine is edited through.

pub mod commands;
mod counting;
pub mod document;
pub mod looks;
pub mod presentation;
pub mod rules;
pub mod screenplay;

pub use commands::{Command, Failure, Opened, WritingEvent};

use crate::{
    Effect,
    editor::{EditorFile, Editors, at_least},
};
use soyeht_protocol::{
    ScreenplayElementKind, WritingDocument, WritingKind, WritingSection, WritingSectionEntry,
    WritingSectionListResult, WritingSlide, WritingStructureResult,
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// A document open in a pane.
#[derive(Debug, Clone)]
pub struct Document {
    pub doc: WritingDocument,
    /// The words of the document and the revisions they were counted at.
    counted: Option<(u32, String, String)>,
    /// The count read the text the pane shows, so the slides and the elements are of it.
    settled: bool,
    /// When it is counted again.
    count: counting::Count,
    /// The scenes of a screenplay, as the engine last counted them.
    scenes: Option<u32>,
    /// The element each line of a screenplay is.
    kinds: screenplay::LineKinds,
    /// The slides of a presentation, as the engine last split them.
    slides: Vec<WritingSlide>,
    /// The document has more elements, scenes or slides than the engine reads.
    past_limits: bool,
}

impl Document {
    fn new(doc: WritingDocument) -> Self {
        Self {
            doc,
            counted: None,
            settled: false,
            count: counting::Count::default(),
            scenes: None,
            kinds: screenplay::LineKinds::default(),
            slides: Vec::new(),
            past_limits: false,
        }
    }

    /// Why the document's structure cannot be shown, when it is past the engine's limits.
    pub fn past_limits_notice(&self) -> Option<String> {
        (self.past_limits && self.doc.kind != WritingKind::Text)
            .then(|| rules::past_limits(&self.doc.kind, self.counted.is_some()))
    }

    /// Whether the document was already past limits before any structure was loaded.
    pub fn blocks_body(&self) -> bool {
        self.past_limits && self.counted.is_none() && self.doc.kind != WritingKind::Text
    }

    /// The words the engine last counted in the document.
    pub fn words(&self) -> Option<u32> {
        self.counted.as_ref().map(|(words, _, _)| *words)
    }

    /// The scenes the engine last counted in the screenplay.
    pub fn scenes(&self) -> Option<u32> {
        self.scenes
    }

    /// The slides the engine last split the presentation into, once it has counted.
    pub fn slides(&self) -> Option<&[WritingSlide]> {
        self.counted.as_ref().map(|_| self.slides.as_slice())
    }
}

/// The documents of one section of one workspace, a page at a time.
#[derive(Debug, Clone, Default)]
pub struct SectionList {
    pub entries: Vec<WritingSectionEntry>,
    /// Where the next page starts, when there is one.
    pub next: Option<String>,
    /// A page is on its way.
    pub loading: bool,
    /// The first page has arrived.
    pub loaded: bool,
    /// The last page asked for could not be read.
    pub failed: bool,
    /// A document is being made in this section.
    pub creating: bool,
}

#[derive(Default)]
pub struct Writings {
    /// The documents open in panes, by file.
    documents: HashMap<String, Document>,
    sections: Vec<((String, &'static str), SectionList)>,
    /// When the window looks again for a count that is due (`until_next_count`).
    wake: Option<Instant>,
}

impl Writings {
    /// The document the pane shows.
    pub fn of_pane(&self, pane_id: &str) -> Option<&Document> {
        self.documents
            .values()
            .find(|document| document.doc.file.pane_id == pane_id)
    }

    /// A fresh connection: the documents the engine lists are the open ones. A count that was
    /// made for the revision the engine still has stays.
    pub fn adopt(&mut self, docs: Vec<WritingDocument>, editors: &Editors) {
        let mut known = std::mem::take(&mut self.documents);
        for doc in docs {
            // What was counted stays while it is of the engine's text, or while the pane shows
            // text the engine does not have, which no count of the engine's is of.
            let unsent = editors
                .file(&doc.file.file_id)
                .is_some_and(EditorFile::differs_from_engine);
            let document = match known.remove(&doc.file.file_id) {
                Some(old)
                    if (old.counted.as_ref())
                        .is_some_and(|(_, at, _)| unsent || *at == doc.file.revision) =>
                {
                    Document {
                        doc,
                        count: counting::Count::default(),
                        ..old
                    }
                }
                _ => Document::new(doc),
            };
            self.documents
                .insert(document.doc.file.file_id.clone(), document);
        }
        // What a list was waiting for was lost with the connection.
        for (_, list) in &mut self.sections {
            list.loading = false;
            list.creating = false;
        }
    }

    /// A document the engine opened in a pane, or told of with the pane's creation.
    pub fn insert(&mut self, doc: WritingDocument) {
        let section = doc.section.clone();
        let workspace_id = doc.file.workspace_id.clone();
        let file_id = doc.file.file_id.clone();
        match self.documents.get_mut(&file_id) {
            Some(known) => {
                let before = std::mem::replace(&mut known.doc, doc);
                let (file, sidecar) = (before.file.revision, before.sidecar_revision);
                // An answer that was on its way while the document changed is the older of the two.
                if at_least(&file, &known.doc.file.revision) {
                    known.doc.file.revision = file;
                }
                if at_least(&sidecar, &known.doc.sidecar_revision) {
                    known.doc.sidecar_revision = sidecar;
                }
            }
            None => {
                self.documents.insert(file_id, Document::new(doc));
            }
        }
        self.clear_creating(&workspace_id, &section);
    }

    /// Clears a section's in-flight creation flag without creating a list entry.
    pub(crate) fn clear_creating(&mut self, workspace_id: &str, section: &WritingSection) {
        let name = rules::name(section);
        if let Some((_, list)) = self
            .sections
            .iter_mut()
            .find(|((workspace, key), _)| workspace == workspace_id && *key == name)
        {
            list.creating = false;
        }
    }

    /// A pane closed with its document.
    pub fn forget_pane(&mut self, pane_id: &str) {
        self.documents
            .retain(|_, document| document.doc.file.pane_id != pane_id);
    }

    /// A workspace closed with its section lists.
    pub fn forget_workspace(&mut self, workspace_id: &str) {
        self.retain_workspaces(|ws| ws != workspace_id);
    }

    /// Drops the section lists of workspaces that are no longer open.
    pub fn retain_workspaces(&mut self, keep: impl Fn(&str) -> bool) {
        self.sections.retain(|((ws, _), _)| keep(ws));
    }

    pub fn section(&self, workspace_id: &str, section: &WritingSection) -> Option<&SectionList> {
        let name = rules::name(section);
        self.sections
            .iter()
            .find(|((workspace, key), _)| workspace == workspace_id && *key == name)
            .map(|(_, list)| list)
    }

    fn list_of(&mut self, workspace_id: &str, section: &WritingSection) -> &mut SectionList {
        let name = rules::name(section);
        let at = self
            .sections
            .iter()
            .position(|((workspace, key), _)| workspace == workspace_id && *key == name);
        let at = at.unwrap_or_else(|| {
            self.sections
                .push(((workspace_id.to_owned(), name), SectionList::default()));
            self.sections.len() - 1
        });
        &mut self.sections[at].1
    }

    /// Asks for the first page of a section, or for the next one when `more`.
    pub fn list(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        more: bool,
    ) -> Vec<Effect> {
        let list = self.list_of(workspace_id, section);
        let cursor = if more { list.next.clone() } else { None };
        if list.loading || (more && cursor.is_none()) {
            return Vec::new();
        }
        list.loading = true;
        list.failed = false;
        vec![Effect::Send(crate::Command::Writing(Command::List {
            workspace_id: workspace_id.to_owned(),
            section: section.clone(),
            cursor,
        }))]
    }

    /// Asks for a document to be made in a section.
    pub fn create(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        submission: rules::Submission,
    ) -> Vec<Effect> {
        let list = self.list_of(workspace_id, section);
        if list.creating {
            return Vec::new();
        }
        list.creating = true;
        vec![Effect::Send(crate::Command::Writing(Command::Create {
            workspace_id: workspace_id.to_owned(),
            section: section.clone(),
            submission,
        }))]
    }

    /// A page of a section arrived.
    fn listed(
        &mut self,
        workspace_id: &str,
        section: &WritingSection,
        cursor: Option<&str>,
        result: WritingSectionListResult,
    ) {
        let list = self.list_of(workspace_id, section);
        list.loading = false;
        list.loaded = true;
        list.failed = false;
        list.next = result.next_cursor;
        // As on the Mac, only the documents of the section's own kind are listed.
        let kind = rules::kind(section);
        let accepted = result
            .entries
            .into_iter()
            .filter(|entry| entry.section == *section && entry.kind == kind);
        if cursor.is_none() {
            list.entries = accepted.collect();
            return;
        }
        for entry in accepted {
            if list.entries.iter().all(|known| known.path != entry.path) {
                list.entries.push(entry);
            }
        }
    }

    /// What the engine told the writing panes, apart from the opening of a document and a
    /// structure, which the state carries out (it owns the panes and the files).
    pub(crate) fn apply(&mut self, event: WritingEvent) {
        match event {
            WritingEvent::Listed {
                workspace_id,
                section,
                cursor,
                result,
            } => self.listed(&workspace_id, &section, cursor.as_deref(), result),
            WritingEvent::Failed(failure) => self.failed(&failure),
            // These the state carries out: it owns the panes and the files.
            WritingEvent::Opened(_) | WritingEvent::Structure(_) | WritingEvent::Formatted(_) => {}
        }
    }

    /// The words and scenes of a document, its slides when the structure is `settled` (no edit
    /// came after the text it read), and when that text is given the element each of its lines is.
    pub(crate) fn structured(
        &mut self,
        structure: WritingStructureResult,
        settled: bool,
        text: Option<&str>,
    ) {
        let Some(document) = self.documents.get_mut(&structure.document.file.file_id) else {
            return;
        };
        document.scenes = Some(u32::try_from(structure.scenes.len()).unwrap_or(u32::MAX));
        document.counted = Some((
            structure.word_count,
            structure.document.file.revision.clone(),
            structure.document.sidecar_revision.clone(),
        ));
        document.past_limits = false;
        document.settled = settled;
        if settled || document.slides.is_empty() {
            document.slides = structure.slides;
        }
        if settled {
            document.count.answered();
        } else {
            // Edits were on their way. If they are refused the text is this revision again, which
            // nothing else would count.
            document.count.again();
        }
        if let Some(text) = text {
            document.kinds = screenplay::LineKinds::of(text, &structure.elements);
        }
        let told = std::mem::replace(&mut document.doc, structure.document).sidecar_revision;
        // An answer from before the last change of the look leaves the structure due.
        if at_least(&told, &document.doc.sidecar_revision) {
            document.doc.sidecar_revision = told;
        }
    }

    /// The text of a writing pane changed: screenplay lines keep their elements and presentation
    /// slide ranges shift with added or removed lines.
    pub fn follow(&mut self, pane_id: &str, text: &str) {
        if let Some(document) = self.of_pane_mut(pane_id)
            && let Some(change) = document.kinds.follow(text)
        {
            presentation::shift_slides(&mut document.slides, &change);
        }
    }

    /// A page replaced the text of a writing pane (undo, another client, refused edit): locally
    /// assumed screenplay kinds are dropped while parsed elements and slides follow the change.
    pub fn replace(&mut self, pane_id: &str, text: &str) {
        if let Some(document) = self.of_pane_mut(pane_id) {
            document.kinds.clear_assumed();
            if let Some(change) = document.kinds.follow(text) {
                presentation::shift_slides(&mut document.slides, &change);
            }
        }
    }

    /// The line of a screenplay pane has just been made the element `kind`.
    pub fn assume(&mut self, pane_id: &str, line: usize, kind: ScreenplayElementKind) {
        if let Some(document) = self.of_pane_mut(pane_id) {
            document.kinds.assume(line, kind);
        }
    }

    /// The element of a line of a screenplay pane, when it is known.
    pub fn kind_at(&self, pane_id: &str, line: usize) -> Option<ScreenplayElementKind> {
        self.of_pane(pane_id)?.kinds.kind_at(line).cloned()
    }

    /// How each line of `text` sits on the page of a screenplay pane.
    pub fn line_styles(&self, pane_id: &str, text: &str) -> Vec<screenplay::LineStyle> {
        self.of_pane(pane_id)
            .map(|document| document.kinds.styles(text))
            .unwrap_or_default()
    }

    fn of_pane_mut(&mut self, pane_id: &str) -> Option<&mut Document> {
        self.documents
            .values_mut()
            .find(|document| document.doc.file.pane_id == pane_id)
    }

    fn failed(&mut self, failure: &Failure) {
        match failure {
            Failure::List {
                workspace_id,
                section,
            } => {
                let list = self.list_of(workspace_id, section);
                list.loading = false;
                list.failed = true;
            }
            Failure::Create {
                workspace_id,
                section,
            } => self.list_of(workspace_id, section).creating = false,
            Failure::Structure {
                file_id,
                past_limits,
            } => {
                if let Some(document) = self.documents.get_mut(file_id) {
                    if *past_limits {
                        document.past_limits = true;
                        document.count.answered();
                    } else if document.counted.is_none() {
                        document.count.retry();
                    } else {
                        document.count.answered();
                    }
                }
            }
        }
    }

    /// What the engine keeps beside the text of a document, such as its look, changed. The
    /// structure brings it, so it is due again even when the text is the same.
    pub(crate) fn sidecar_changed(&mut self, file_id: &str, sidecar_revision: &str) {
        if let Some(document) = self.documents.get_mut(file_id)
            && at_least(sidecar_revision, &document.doc.sidecar_revision)
        {
            sidecar_revision.clone_into(&mut document.doc.sidecar_revision);
        }
    }

    /// The counts to ask for now (`counting`). Between two writes they go before the next one: a
    /// count is of one revision, and nothing waits for its answer.
    pub fn counts_due(&mut self, editors: &Editors, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        for document in self.documents.values_mut() {
            let Some(file) = editors.file(&document.doc.file.file_id) else {
                continue;
            };
            let revision = &file.doc.revision;
            // A pane that shows an edit the engine would not have, or that is paused, or whose
            // page has not caught up to the file's revision yet, is not counted.
            if !file.takes_keys()
                || file
                    .page
                    .as_ref()
                    .is_none_or(|page| page.revision != *revision)
            {
                continue;
            }
            let sidecar = &document.doc.sidecar_revision;
            let key = format!("{revision}\0{sidecar}");
            if document.settled
                && (document.counted.as_ref())
                    .is_some_and(|(_, rev, sc)| rev == revision && sc == sidecar)
            {
                document.count.is_known(&key);
            } else if document.count.is_due(&key, file.has_unsent(), now) {
                effects.push(Effect::Send(crate::Command::Writing(Command::Structure {
                    file_id: file.doc.file_id.clone(),
                    revision: revision.clone(),
                })));
            }
        }
        effects
    }

    /// How long until a count is due, once for each time it is: nothing else would make the
    /// window look then. One that is due while edits are on their way goes with their answer.
    pub fn until_next_count(&mut self, now: Instant) -> Option<Duration> {
        let next = self
            .documents
            .values()
            .filter_map(|document| document.count.next())
            .filter(|due| *due > now)
            .min()?;
        if self.wake.is_some_and(|wake| wake > now && wake <= next) {
            return None;
        }
        self.wake = Some(next);
        Some(next - now)
    }

    /// The window looks now. It may do so a little early, and then waits for what is left.
    pub fn woke(&mut self) {
        self.wake = None;
    }
}

#[cfg(test)]
mod tests;
