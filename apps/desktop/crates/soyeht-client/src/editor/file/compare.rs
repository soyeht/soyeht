//! The read-only view of the disk text of a file in conflict (contract 09 item 15): `file.read`
//! with `source: "disk"`, one page at a time. While it is open nothing the person does in the
//! editor reaches the draft, and it shows no text of an older disk version than the engine told of.

use super::{EditorFile, send};
use crate::{
    Effect,
    editor::{
        at_least,
        commands::{EditorCommand, PageRequest},
        page::Line,
        viewport::PAGE_LINES,
    },
};
use soyeht_protocol::FileReadResult;
use std::sync::Arc;

/// How many lines are asked for to learn whether the text goes on after a page: the engine
/// counts no lines of the disk text, and refuses a read that starts past its end.
const PROBE_LINES: u32 = 1;

#[derive(Debug, Clone, Default)]
pub(super) struct Compare {
    /// The disk version that the pages and the read on its way are of.
    of: String,
    /// The first line of the page the view is to show.
    from_line: u32,
    /// The first lines of the pages before it, the nearest last.
    before: Vec<u32>,
    page: Option<DiskPage>,
    /// The read on its way.
    reading: Option<PageRequest>,
    /// Why the last read failed. Nothing is asked again until the person says so.
    failure: Option<String>,
}

#[derive(Debug, Clone)]
struct DiskPage {
    from_line: u32,
    lines: Arc<Vec<String>>,
    /// Whether the text goes on after it, once the engine said.
    more: Option<bool>,
}

impl DiskPage {
    /// The line after the last one the page holds.
    fn end(&self) -> u32 {
        let lines = u32::try_from(self.lines.len()).unwrap_or(u32::MAX);
        self.from_line.saturating_add(lines)
    }
}

/// What the view of the disk text shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskView {
    /// The first line of the page and its lines, when the page held is of the disk version of
    /// the conflict.
    pub page: Option<(u32, Arc<Vec<String>>)>,
    pub earlier: bool,
    pub later: bool,
    /// Why the last read failed.
    pub failure: Option<String>,
}

impl EditorFile {
    /// The view of the disk text, while it is open.
    pub fn disk_view(&self) -> Option<DiskView> {
        let compare = self.compare.as_ref()?;
        let page = compare
            .page
            .as_ref()
            .filter(|_| compare.of == self.doc.disk_revision);
        Some(DiskView {
            page: page.map(|page| (page.from_line, page.lines.clone())),
            earlier: page.is_some() && !compare.before.is_empty(),
            later: page.is_some_and(|page| page.more == Some(true)),
            failure: compare.failure.clone(),
        })
    }

    /// Shows the disk text of a file in conflict.
    pub fn compare(&mut self) {
        if self.doc.conflicted {
            self.compare.get_or_insert_with(Compare::default);
        }
    }

    /// A new connection: what was read, and the read on its way, are of the one before.
    pub(super) fn restart_compare(&mut self) {
        if let Some(compare) = self.compare.as_mut() {
            *compare = Compare::default();
        }
    }

    /// Goes back from the disk text to the draft.
    pub fn close_compare(&mut self) {
        self.compare = None;
    }

    /// Whether the disk text is asked for and not on screen, so that a choice has no text of
    /// the disk to name.
    pub(super) fn disk_unread(&self) -> bool {
        self.disk_view().is_some_and(|view| view.page.is_none())
    }

    /// Asks for what the view lacks: its page, else whether the text goes on after it. Called as
    /// the view is drawn.
    pub fn compare_sync(&mut self) -> Vec<Effect> {
        let disk_revision = &self.doc.disk_revision;
        let Some(compare) = self.compare.as_mut() else {
            return Vec::new();
        };
        if compare.of != *disk_revision {
            // Another disk text: it is read from its head.
            *compare = Compare {
                of: disk_revision.clone(),
                ..Compare::default()
            };
        }
        if compare.reading.is_some() || compare.failure.is_some() {
            return Vec::new();
        }
        let (from_line, lines) = match &compare.page {
            None => (compare.from_line, PAGE_LINES),
            Some(page) if page.more.is_none() => (page.end(), PROBE_LINES),
            Some(_) => return Vec::new(),
        };
        let request = PageRequest {
            file_id: self.doc.file_id.clone(),
            from_line,
            lines,
            attempt: 0,
        };
        compare.reading = Some(request.clone());
        vec![send(EditorCommand::ReadDisk(request))]
    }

    /// The engine's answer to a read of the disk text.
    pub(crate) fn disk_read(
        &mut self,
        request: &PageRequest,
        result: &FileReadResult,
    ) -> Vec<Effect> {
        let Some(compare) = self
            .compare
            .as_mut()
            .filter(|compare| compare.reading.as_ref() == Some(request))
        else {
            return Vec::new();
        };
        compare.reading = None;
        if !result.file.conflicted {
            return self.changed_elsewhere(result.file.clone());
        }
        let disk_revision = &result.file.disk_revision;
        if *disk_revision != compare.of {
            // The disk changed after the read was asked for, perhaps before any notification
            // said so: the new text is read from its head.
            if !at_least(&self.doc.disk_revision, disk_revision) {
                self.doc.disk_revision.clone_from(disk_revision);
            }
            *compare = Compare::default();
        } else if request.lines == PROBE_LINES {
            if let Some(page) = compare.page.as_mut() {
                page.more = Some(true);
            }
        } else {
            compare.page = Some(DiskPage {
                from_line: result.from_line,
                lines: Arc::new(
                    result
                        .lines
                        .iter()
                        .map(|line| Line::plain(&line.text).text)
                        .collect(),
                ),
                more: None,
            });
        }
        Vec::new()
    }

    /// A read of the disk text did not come. `reason` is `None` when the engine refused it as
    /// starting past the end of the text.
    pub(crate) fn disk_failed(&mut self, request: &PageRequest, reason: Option<String>) {
        let Some(compare) = self
            .compare
            .as_mut()
            .filter(|compare| compare.reading.as_ref() == Some(request))
        else {
            return;
        };
        compare.reading = None;
        match reason {
            Some(reason) => compare.failure = Some(reason),
            None if request.lines == PROBE_LINES => {
                if let Some(page) = compare.page.as_mut() {
                    page.more = Some(false);
                }
            }
            // The page asked for is past the end: the text is read from its head.
            None => *compare = Compare::default(),
        }
    }

    /// Asks again for what could not be read.
    pub fn retry_disk(&mut self) {
        if let Some(compare) = self.compare.as_mut() {
            compare.failure = None;
        }
    }

    /// Shows the lines after those of the page.
    pub fn later_disk_lines(&mut self) {
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        if let Some(page) = compare.page.take_if(|page| page.more == Some(true)) {
            compare.before.push(page.from_line);
            compare.from_line = page.end();
        }
    }

    /// Shows the page that was before this one.
    pub fn earlier_disk_lines(&mut self) {
        let Some(compare) = self.compare.as_mut() else {
            return;
        };
        if let Some(from_line) = compare.before.pop() {
            compare.from_line = from_line;
            compare.page = None;
            compare.reading = None;
            compare.failure = None;
        }
    }
}
