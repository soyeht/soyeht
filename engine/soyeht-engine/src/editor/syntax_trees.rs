//! The syntax trees of the open files, parsed off the Core lock (ADR 0079).
//!
//! A parse takes as long as the text is large, and seconds when the text is not what its language
//! says. So a key never waits for one: it moves the tree there is with the text and asks for a new
//! one. The tick, or the read that comes first, starts the parse in a job of its own, and its tree
//! is taken under the lock only if the text is still the one it was made of. One job runs per file:
//! the keys typed meanwhile ask for one more parse at its end.
//!
//! The cost follows what a person looks at, not how many files are open: a text is parsed when a
//! page of it is asked for or somebody types in it, never because its tab exists. At most
//! `MOST_PARSES` run at once, and only the `KEPT_TREES` files last used keep a tree.
//!
//! A parse has a time to end in. One that does not is given up, and the file has no colors (or, typed
//! in meanwhile, the older ones) until nobody has typed for a while. Then it gets more time, and if
//! that is not enough either, the next try waits for the text to change. A text longer than
//! `PARSED_TEXT_BYTES` is not parsed at all.

use super::service::{OpenDocument, Service, text_of};
use crate::{
    core::Core, disk_walk, errors, errors::Result, offload::Done, streak::Streak, tick_due::Next,
};
use soyeht_editor::{
    AppliedEdit, PARSED_TEXT_BYTES, SyntaxDocument, SyntaxParse, SyntaxTree, TextBuffer, Tree,
};
use soyeht_platform::log::{Failure, Line};
use soyeht_protocol::{EditorLanguage, EditorLine, shared_text::SharedText};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the parse after a key may take: it runs again after the next one.
pub(super) const KEY_BUDGET: Duration = Duration::from_millis(500);
/// How long a parse may take when nobody is typing, or when there are no colors to show meanwhile.
const IDLE_BUDGET: Duration = Duration::from_secs(5);
/// The longest a read waits for the tree of the text it shows.
pub(super) const READ_WAIT: Duration = Duration::from_millis(250);
/// After a parse was given up, how long the file must be left alone before the next one: twice this
/// after the first, up to the longest.
const IDLE_MS: i64 = 1_000;
const LONGEST_IDLE_MS: i64 = 60_000;

/// How many parses run at once, whatever the number of files. More wait for one to end.
const MOST_PARSES: usize = 4;
/// How many files keep their tree. Their texts together are no longer than the longest text that is
/// parsed (`PARSED_TEXT_BYTES`), which bounds the memory. Another file is parsed again when it is
/// read again.
const KEPT_TREES: usize = 8;

/// What the hook of the disk work calls a parse (`Hooks::before_disk_work`).
const PARSE: &str = "editor.syntax";
/// The job that lets go of trees nothing shows.
const RETIRED_KEY: &str = "editor.syntax_retired";

fn job_key(file_id: &str) -> String {
    format!("{PARSE}:{file_id}")
}

/// The text of an open file with its colors, and when they are parsed again.
pub(super) struct Syntax {
    /// The text with its lines and colors, from the first page asked for. A file that is only open
    /// has none.
    document: Option<SyntaxDocument>,
    /// When to start the parse of the text as it is; `None` when nothing asked for it.
    due_ms: Option<i64>,
    /// The parses that did not end in time, since one did as fast as typing needs.
    given_up: Streak,
    /// The longer time was not enough for the text as it is, so only another text is worth a try.
    hopeless: bool,
    /// When the colors were last used, by the count of `Service::tree_uses`.
    used: u64,
}

impl Syntax {
    pub(super) fn new(document: Option<SyntaxDocument>) -> Self {
        Self {
            document,
            due_ms: None,
            given_up: Streak::retrying(IDLE_MS, LONGEST_IDLE_MS),
            hopeless: false,
            used: 0,
        }
    }

    /// Takes the text a key made. The colors move with it. Gives back the tree of a text that is
    /// now too long to have one.
    pub(super) fn edited(
        &mut self,
        buffer: TextBuffer,
        applied: &[Vec<AppliedEdit>],
        now_ms: i64,
    ) -> Option<Tree> {
        let document = self.document.as_mut();
        let unused = document.and_then(|document| document.edited(buffer, applied));
        self.hopeless = false;
        self.want_tree(now_ms);
        unused
    }

    /// Asks for the tree of the text as it is: at once, or for a text whose last parse was given up
    /// once the file has been left alone.
    fn want_tree(&mut self, now_ms: i64) {
        self.due_ms = self.wants_tree().then(|| {
            let wait = match self.given_up.attempts() {
                0 => 0,
                _ => self.given_up.next_delay_ms(),
            };
            now_ms.saturating_add(wait)
        });
    }

    pub(super) fn forget(&mut self) -> Option<Tree> {
        self.document.as_mut()?.forget_tree()
    }

    fn has_tree(&self) -> bool {
        self.document.as_ref().is_some_and(SyntaxDocument::has_tree)
    }

    fn wants_tree(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(SyntaxDocument::wants_tree)
    }
}

impl OpenDocument {
    /// The document of the file's text.
    pub(super) fn document(&self) -> Option<&SyntaxDocument> {
        let document = self.syntax.document.as_ref()?;
        document
            .is_of(text_of(&self.file), &self.file.language)
            .then_some(document)
    }

    /// Lets go of the document when something else than an edit changed the file's text, and gives
    /// back its tree. The next page asked for makes the one of the new text.
    pub(super) fn follow_text(&mut self) -> Option<Tree> {
        if self.document().is_some() {
            return None;
        }
        let tree = self.syntax.forget();
        self.syntax.document = None;
        self.syntax.due_ms = None;
        self.syntax.hopeless = false;
        tree
    }
}

/// A tree and the time it took to make.
type Parsed = (SyntaxTree, Duration);

/// Parses within `budget`; `None` when that is not enough. Refused on a thread that holds the Core
/// lock: every parse of the engine is made here.
fn parse_off_the_lock(parse: SyntaxParse, budget: Duration) -> Result<Option<Parsed>> {
    disk_walk::refuse_under_lock("a syntax parse").map_err(errors::io)?;
    let started = Instant::now();
    match parse.parse_while(|| started.elapsed() < budget) {
        Ok(tree) => Ok(Some((tree, started.elapsed()))),
        Err(soyeht_editor::Error::ParserStopped) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// How many of the trees whose texts have these many bytes are kept, from the one last used.
fn trees_to_keep(texts: impl Iterator<Item = usize>) -> usize {
    let mut bytes = 0;
    texts
        .take(KEPT_TREES)
        .take_while(|text| {
            bytes += text;
            bytes <= PARSED_TEXT_BYTES
        })
        .count()
}

/// The lines of a text that is not the one an editor holds: a version, the disk or a draft in a
/// conflict. It has its colors when they are ready within the time a key's parse has.
pub(super) fn page_of(
    text: SharedText,
    language: EditorLanguage,
    from_line: usize,
    line_count: usize,
) -> Result<Vec<EditorLine>> {
    let mut document = SyntaxDocument::new(text, language);
    if let Some(parse) = document.parse()
        && let Some((tree, _)) = parse_off_the_lock(parse, KEY_BUDGET)?
    {
        document.adopt(tree);
    }
    soyeht_editor::project(&document, from_line, line_count).map_err(Into::into)
}

impl Service {
    /// The files whose parse is to start now.
    fn due_trees(&self, now_ms: i64) -> Vec<String> {
        self.open
            .iter()
            .filter(|(_, item)| item.syntax.due_ms.is_some_and(|due| due <= now_ms))
            .map(|(file_id, _)| file_id.clone())
            .collect()
    }

    /// When each file that waits for a parse is to get it.
    fn tree_times(&self) -> impl Iterator<Item = (&str, i64)> {
        self.open
            .iter()
            .filter_map(|(file_id, item)| Some((file_id.as_str(), item.syntax.due_ms?)))
    }

    /// The parse of the file's text as it is, with the time it has.
    fn take_parse(&mut self, file_id: &str) -> Option<(SyntaxParse, Duration)> {
        self.use_tree(file_id);
        let syntax = &mut self.open.get_mut(file_id)?.syntax;
        syntax.due_ms = None;
        let budget = if syntax.has_tree() && syntax.given_up.attempts() == 0 {
            KEY_BUDGET
        } else {
            IDLE_BUDGET
        };
        Some((syntax.document.as_mut()?.parse()?, budget))
    }

    /// Takes what a parse of `text` that had `budget` made.
    fn finish_parse(
        &mut self,
        file_id: &str,
        (text, budget): (&SharedText, Duration),
        parsed: Result<Option<Parsed>>,
        now_ms: i64,
    ) {
        let Some(item) = self.open.get_mut(file_id) else {
            if let Ok(Some((tree, _))) = parsed {
                self.retired_trees.push(tree.into_tree());
            }
            return;
        };
        let syntax = &mut item.syntax;
        let kind = match parsed {
            Ok(Some((tree, took))) => {
                if took <= KEY_BUDGET {
                    syntax.given_up.succeed();
                }
                let unused = match &mut syntax.document {
                    Some(document) => document.adopt(tree),
                    None => Some(tree.into_tree()),
                };
                self.retired_trees.extend(unused);
                self.keep_last_used();
                return;
            }
            Ok(None) => "out_of_time".to_owned(),
            Err(error) => error.failure_kind(),
        };
        // Meant to count for a text that is gone too: the text that took its place is most likely
        // as slow to parse, so its own try waits as well.
        let report = syntax.given_up.fail(&kind);
        if !text_of(&item.file).is_same(text) {
            // It says nothing about the text there is now, whose colors were moved with the keys.
            syntax.want_tree(now_ms);
        } else {
            self.retired_trees.extend(syntax.forget());
            if budget < IDLE_BUDGET {
                syntax.want_tree(now_ms);
            } else {
                syntax.hopeless = true;
            }
        }
        if report {
            self.records.push(
                Line::new("engine.editor_syntax_given_up")
                    .field("fileId", file_id)
                    .field("kind", kind)
                    .field("attempts", syntax.given_up.attempts()),
            );
        }
    }

    /// Says that the colors of the file are used now.
    fn use_tree(&mut self, file_id: &str) {
        self.tree_uses += 1;
        if let Some(item) = self.open.get_mut(file_id) {
            item.syntax.used = self.tree_uses;
        }
    }

    /// Takes the trees away from all but the files last used.
    fn keep_last_used(&mut self) {
        let mut kept: Vec<_> = self
            .open
            .values_mut()
            .map(|item| &mut item.syntax)
            .filter(|syntax| syntax.has_tree())
            .collect();
        kept.sort_by_key(|syntax| std::cmp::Reverse(syntax.used));
        let texts = kept.iter().filter_map(|syntax| syntax.document.as_ref());
        let room = trees_to_keep(texts.map(|document| document.buffer().byte_len()));
        let unused = kept.into_iter().skip(room);
        self.retired_trees.extend(unused.filter_map(Syntax::forget));
    }

    /// Whether `text` is the one the editor holds for the file, so its page comes from there.
    pub(super) fn holds(&self, file_id: &str, text: &SharedText) -> bool {
        self.open
            .get(file_id)
            .is_some_and(|item| text_of(&item.file).is_same(text))
    }

    /// The lines of the file's text, with the colors there are.
    pub(super) fn page(
        &self,
        file_id: &str,
        from_line: usize,
        line_count: usize,
    ) -> Result<Vec<EditorLine>> {
        let document = self.open.get(file_id).and_then(OpenDocument::document);
        let document = document.ok_or_else(|| errors::not_found("Open file not found"))?;
        soyeht_editor::project(document, from_line, line_count).map_err(Into::into)
    }

    /// Has the text of a page parsed, unless its colors are there or that is no use. Says whether
    /// the tree is being made or can be now, and not only after the file has been left alone.
    fn read_tree(&mut self, file_id: &str, running: bool, now_ms: i64) -> bool {
        self.use_tree(file_id);
        let Some(OpenDocument { file, syntax, .. }) = self.open.get_mut(file_id) else {
            return false;
        };
        syntax.document.get_or_insert_with(|| {
            SyntaxDocument::new(text_of(file).clone(), file.language.clone())
        });
        if !running && syntax.due_ms.is_none() && !syntax.hopeless {
            syntax.want_tree(now_ms);
        }
        syntax.wants_tree() && (running || syntax.due_ms.is_some_and(|due| due <= now_ms))
    }
}

/// Starts the parses that are due, and lets go of the trees nothing shows any more.
pub(super) fn advance(core: &mut Core) {
    for file_id in core.editor.due_trees(core.now_ms()) {
        start_parse(core, &file_id);
    }
    if core.editor.retired_trees.is_empty() || !core.background.accepts(RETIRED_KEY) {
        return;
    }
    // To free the nodes of a large tree takes milliseconds, so it is not for the workers that flush
    // what the terminals print.
    let retired = std::mem::take(&mut core.editor.retired_trees);
    core.background.run_alone(RETIRED_KEY);
    let started = core.spawn_background(
        RETIRED_KEY.into(),
        move || {
            drop(retired);
            Ok(())
        },
        |_, freed| freed,
    );
    errors::log_if_failed("engine.editor_syntax_not_started", started);
}

/// The signals of the parses that run.
fn parses(core: &Core) -> impl Iterator<Item = &Arc<Done>> {
    let jobs = core.background.alone_jobs();
    jobs.filter(|(key, _)| crate::offload::subsystem(key) == PARSE)
        .map(|(_, done)| done)
}

/// When the tick must look at the parses again. The end of a job kicks the tick, so a file
/// whose parse runs, or has no room beside the others, waits for that.
pub(super) fn next_due(core: &Core, next: &mut Next, now_ms: i64) {
    if parses(core).count() < MOST_PARSES {
        for (file_id, due) in core.editor.tree_times() {
            if !core.background.is_active(&job_key(file_id)) {
                next.at_ms(now_ms, due);
            }
        }
    }
    let retired = !core.editor.retired_trees.is_empty();
    if retired && !core.background.is_active(RETIRED_KEY) {
        next.now();
    }
}

fn start_parse(core: &mut Core, file_id: &str) {
    let key = job_key(file_id);
    if parses(core).count() >= MOST_PARSES || !core.background.accepts(&key) {
        return;
    }
    let Some((parse, budget)) = core.editor.take_parse(file_id) else {
        return;
    };
    let allowed = core.hooks.syntax_budget(budget);
    let hooks = Arc::clone(&core.hooks);
    let (applied, text) = (file_id.to_owned(), parse.text().clone());
    // A thread of its own: the shared workers also flush what the terminals print.
    core.background.run_alone(&key);
    let started = core.spawn_background(
        key,
        move || {
            hooks.before_disk_work(PARSE);
            parse_off_the_lock(parse, allowed)
        },
        move |core, parsed| {
            let now = core.now_ms();
            core.editor
                .finish_parse(&applied, (&text, budget), parsed, now);
            Ok(())
        },
    );
    errors::log_if_failed("engine.editor_syntax_not_started", started);
}

/// The job to wait for before the colors of the file's text are looked for again: the one that
/// makes its tree, started if it has to be, or one that makes room for it. `None` when the
/// colors are those of the text, or will not come soon.
pub(super) fn tree_on_its_way(core: &mut Core, file_id: &str) -> Option<Arc<Done>> {
    let key = job_key(file_id);
    let (running, now) = (core.background.is_active(&key), core.now_ms());
    if !core.editor.read_tree(file_id, running, now) {
        return None;
    }
    start_parse(core, file_id);
    let own = core.background.done_of(&key);
    own.or_else(|| parses(core).next().cloned())
}

#[cfg(test)]
mod tests;
