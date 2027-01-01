//! The search of the find bar (contract 09, item 9b). The engine searches the whole file, and the
//! replica keeps what was asked until it has an answer: the text it has is the one searched, so a
//! search waits for the edits on their way. Every search ends in a count or in why there is none.

use super::{EditorFile, send};
use crate::{
    Effect, Error,
    editor::{
        commands::{EditorCommand, PageRequest},
        selection::Selection,
    },
};
use soyeht_protocol::{
    FileFindQuery, FileFindResult, TextPosition, client_policy::EDITOR_EDITS_HELD,
};

/// What the replica is asked to search for, and what came of it.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// Numbers the requests: only the answer to the newest one is taken.
    seq: u64,
    /// The numbered search with no answer yet, whether sent or waiting for edits.
    pending: Option<u64>,
    /// The pending search is asked once a newer page has come.
    awaits_page: bool,
    /// What is searched for, while a bar asks for it: it is asked again when the text changes.
    asked: Option<FileFindQuery>,
    /// The search the person asked for that has no answer yet: where it started and which way.
    /// Its match takes the selection, however often the search has to be asked.
    going: Option<(TextPosition, bool)>,
    pub result: Option<FileFindResult>,
    /// Why there is no count.
    pub problem: Option<String>,
    /// The engine has not answered the pending search within the bar's wait.
    pub waiting: bool,
}

impl Search {
    /// The numbered search that has no answer yet, for the view's wait timer.
    pub fn pending(&self) -> Option<u64> {
        self.pending
    }

    /// The person went on in the text: a match that comes now is counted and not selected, or
    /// their next key would replace it.
    pub(super) fn keep_caret(&mut self) {
        self.going = None;
    }

    /// A newer page is being read: answers to an earlier search are dropped while `going` waits.
    pub(super) fn wait_for_page(&mut self) {
        if self.pending.is_some() {
            self.seq += 1;
            self.pending = Some(self.seq);
            self.awaits_page = true;
        }
    }

    /// There is no count, for `problem`; what was on its way takes the selection nowhere.
    fn fail(&mut self, problem: String) {
        self.pending = None;
        self.awaits_page = false;
        self.going = None;
        self.result = None;
        self.waiting = false;
        self.problem = Some(problem);
    }
}

impl EditorFile {
    /// Where the selection is, or where it is heading once the page that holds it arrives.
    pub fn target_selection(&self) -> &Selection {
        self.pending
            .as_ref()
            .map_or(&self.selection, |(_, target)| target)
    }

    /// The person searches the whole file for `query` from `from`: the match takes the selection.
    pub fn find(&mut self, query: FileFindQuery, from: TextPosition, forward: bool) -> Vec<Effect> {
        // The count of other words is not left up while these wait for the edits.
        if self.has_unsent() && self.search.asked.as_ref() != Some(&query) {
            self.search.result = None;
        }
        self.search.asked = Some(query);
        self.search.going = Some((from, forward));
        self.search_again()
    }

    /// Asks the engine for what is searched for: once more after the edits have reached it, or
    /// after a page was read, for the matches on it.
    pub(super) fn search_again(&mut self) -> Vec<Effect> {
        let Some(query) = self.search.asked.clone() else {
            return Vec::new();
        };
        // An answer to an earlier request is about other words or an older text.
        self.search.seq += 1;
        self.search.awaits_page = false;
        self.search.waiting = false;
        if let Some(why) = self.search_blocked() {
            self.search.fail(why);
            return Vec::new();
        }
        self.search.pending = Some(self.search.seq);
        let Some(page) = self.page.as_ref().filter(|_| !self.has_unsent()) else {
            self.search.problem = None;
            return Vec::new();
        };
        // A count made again starts at the match it was on and looks forward, whichever way the
        // person had stepped to it: looking back from there would give the match before.
        let (from, forward) = self.search.going.clone().unwrap_or_else(|| {
            let current = self.search.result.as_ref().and_then(|r| r.current.as_ref());
            let from = current.map_or_else(
                || self.selection.range().start,
                |found| found.range.start.clone(),
            );
            (from, true)
        });
        vec![send(EditorCommand::Find {
            seq: self.search.seq,
            file_id: self.doc.file_id.clone(),
            revision: self.doc.revision.clone(),
            query,
            from,
            forward,
            page: PageRequest {
                file_id: self.doc.file_id.clone(),
                from_line: page.from_line,
                lines: page.len(),
                attempt: 0,
            },
        })]
    }

    /// Why the engine does not have the text to search, when waiting will not bring it.
    fn search_blocked(&self) -> Option<String> {
        if self.offline {
            Some(Error::Disconnected.to_string())
        } else {
            self.holds_edits().then(|| EDITOR_EDITS_HELD.to_owned())
        }
    }

    /// The edits stopped on their way: a bar that is waiting for them says why.
    pub(in crate::editor) fn search_held(&mut self) {
        if let Some(why) = self
            .search_blocked()
            .filter(|_| self.search.asked.is_some())
        {
            self.search.fail(why);
        }
    }

    /// The page a search waits for did not come, and no other is on its way.
    pub(in crate::editor) fn search_not_read(&mut self, reason: &str) {
        if self.search.awaits_page && self.reading.is_none() {
            self.search.fail(reason.to_owned());
        }
    }

    /// Whether what came for the request `seq` is about the text and the words asked now. What was
    /// typed since is searched once the engine has it.
    fn is_the_search(&self, seq: u64) -> bool {
        self.search.pending == Some(seq) && !self.has_unsent()
    }

    /// What the search found. The match of a search the person asked for is selected, and when the
    /// page does not hold it the page that does is read and the matches on it asked for.
    pub fn found(&mut self, seq: u64, result: FileFindResult) -> Vec<Effect> {
        if !self.is_the_search(seq) {
            return Vec::new();
        }
        let going = self.search.going.take();
        let current = result.current.clone();
        self.search.pending = None;
        self.search.waiting = false;
        self.search.result = Some(result);
        self.search.problem = None;
        let Some(found) = current.filter(|_| going.is_some()) else {
            return Vec::new();
        };
        self.place(Selection::selecting(found.range.start, found.range.end))
    }

    /// The search was refused or got no answer.
    pub fn find_failed(&mut self, seq: u64, reason: String) {
        if self.is_the_search(seq) {
            self.search.fail(reason);
        }
    }

    /// The wait for the numbered search `seq` is over without an answer.
    pub fn search_waited(&mut self, seq: u64) -> bool {
        if self.search.pending != Some(seq) || self.search.waiting {
            return false;
        }
        self.search.result = None;
        self.search.problem = None;
        self.search.waiting = true;
        true
    }

    /// Forgets the search: the bar was closed.
    pub fn stop_search(&mut self) {
        self.search = Search {
            seq: self.search.seq + 1,
            ..Search::default()
        };
    }
}
