//! Unsent composer drafts of this computer's own engine, kept in the profile directory so they
//! survive a restart (contract 03, R21).

use super::returned_text;
use soyeht_platform::fs::{WriteMode, write_atomic};
use soyeht_protocol::limits::PROMPT_BYTES;
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

/// The file, inside the profile directory.
const FILE: &str = "composer-drafts.json";

/// How long after the last change the file is written.
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Most drafts written to the file at once.
const MAX_DRAFTS: usize = 100;

/// Unsent composer texts of this computer's own engine, on their way to and from the file.
pub struct KeptDrafts {
    directory: PathBuf,
    /// Texts read at start and not yet given to a pane's field.
    restored: BTreeMap<String, String>,
    /// Current texts of panes whose field has been opened in this run.
    live: BTreeMap<String, String>,
    /// Prompts cleared from a field and waiting for the engine to take or return them.
    in_flight: BTreeMap<String, Vec<String>>,
    /// The filtered map last written to (or read from) disk.
    last_written: BTreeMap<String, String>,
    /// The filtered map currently held, for change detection.
    held: BTreeMap<String, String>,
    /// When `held` last changed and differed from `last_written`.
    dirty_since: Option<Instant>,
    /// False when the file could not be read or parsed; nothing overwrites it until new text is
    /// typed.
    intact: bool,
    /// True after a write failed, so the failure is logged once until a write works.
    write_failed: bool,
}

impl KeptDrafts {
    /// Reads `composer-drafts.json` from `directory`. A missing file starts empty; an unreadable
    /// or malformed file is logged and left untouched until the person types something new.
    pub fn load(directory: PathBuf) -> Self {
        let mut intact = true;
        let restored = match fs::read_to_string(directory.join(FILE)) {
            Ok(text) => match serde_json::from_str::<BTreeMap<String, String>>(&text) {
                Ok(map) => keep_valid(map),
                // Malformed JSON: logged without content or path and preserved until new typing.
                Err(error) => {
                    let kind = format!("{:?}", error.classify());
                    soyeht_platform::log::event(
                        "desktop.composer_drafts_invalid",
                        &[("kind", &kind)],
                    );
                    intact = false;
                    BTreeMap::new()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => {
                soyeht_platform::log::failure("desktop.composer_drafts_unreadable", &error);
                intact = false;
                BTreeMap::new()
            }
        };
        let last_written = restored.clone();
        let held = restored.clone();
        Self {
            directory,
            restored,
            live: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            last_written,
            held,
            dirty_since: None,
            intact,
            write_failed: false,
        }
    }

    /// Gives the draft loaded at start for `pane_id` to its newly created field, once.
    pub fn take_restored(&mut self, pane_id: &str) -> Option<String> {
        let text = self.restored.remove(pane_id)?;
        self.live.insert(pane_id.to_owned(), text.clone());
        Some(text)
    }

    /// Records the current text of every open composer field of the local engine.
    pub fn sync<'a, 'b>(
        &mut self,
        fields: impl IntoIterator<Item = (&'a str, &'b str)>,
        now: Instant,
    ) {
        let mut next = BTreeMap::new();
        for (pane_id, text) in fields {
            if !text.is_empty() {
                next.insert(pane_id.to_owned(), text.to_owned());
            }
        }
        self.intact |= !next.is_empty();
        self.live = next;
        self.refresh(now);
    }

    /// Drops drafts for panes that are no longer on the local engine.
    pub fn prune<'a>(&mut self, open_panes: impl IntoIterator<Item = &'a str>, now: Instant) {
        let open: HashSet<&str> = open_panes.into_iter().collect();
        self.restored.retain(|id, _| open.contains(id.as_str()));
        self.live.retain(|id, _| open.contains(id.as_str()));
        self.in_flight.retain(|id, _| open.contains(id.as_str()));
        self.refresh(now);
    }

    /// Keeps `text` after `submit_prompt` cleared the field, until the engine takes or returns it.
    pub fn sent(&mut self, pane_id: &str, text: String, now: Instant) {
        self.intact = true;
        self.live.remove(pane_id);
        self.in_flight
            .entry(pane_id.to_owned())
            .or_default()
            .push(text);
        self.refresh(now);
    }

    /// The engine took `typed`. One that was not sent from a composer changes nothing.
    pub fn taken(&mut self, pane_id: &str, typed: &str, now: Instant) {
        self.arrived(pane_id, typed);
        self.refresh(now);
    }

    /// What the engine did not take is back in the pane's field, whose whole text is `field`.
    pub fn returned(&mut self, pane_id: &str, typed: &str, field: &str, now: Instant) {
        self.arrived(pane_id, typed);
        self.live.insert(pane_id.to_owned(), field.to_owned());
        self.refresh(now);
    }

    /// Takes the messages of `typed` off the way. Several that came back are one text, in the
    /// order they failed (`returned_text`).
    fn arrived(&mut self, pane_id: &str, typed: &str) {
        let Some(sent) = self.in_flight.get_mut(pane_id) else {
            return;
        };
        let mut rest = typed;
        let next = |rest: &str, text: &String| {
            rest.strip_prefix(text.as_str())
                .is_some_and(|after| after.is_empty() || after.starts_with("\n\n"))
        };
        while let Some(at) = sent.iter().position(|text| next(rest, text)) {
            rest = rest[sent.remove(at).len()..].trim_start_matches("\n\n");
        }
        if sent.is_empty() {
            self.in_flight.remove(pane_id);
        }
    }

    /// Writes the file when what is held has changed and the debounce window has passed.
    pub fn tick(&mut self, now: Instant) {
        if let Some(since) = self.dirty_since
            && now.saturating_duration_since(since) >= DEBOUNCE
        {
            self.write();
        }
    }

    /// Writes the file at once if what is held differs from the last write.
    pub fn flush(&mut self) {
        self.write();
    }

    fn compose(&self) -> BTreeMap<String, String> {
        let mut combined = self.restored.clone();
        for (pane_id, queued) in &self.in_flight {
            if let Some(text) = join_queued(queued) {
                combined.insert(pane_id.clone(), text);
            }
        }
        for (pane_id, text) in &self.live {
            match combined.get_mut(pane_id) {
                Some(earlier) => *earlier = returned_text(earlier, text),
                None => {
                    combined.insert(pane_id.clone(), text.clone());
                }
            }
        }
        keep_valid(combined)
    }

    fn refresh(&mut self, now: Instant) {
        let next = self.compose();
        if next != self.held {
            self.held = next;
            self.dirty_since = (self.held != self.last_written).then_some(now);
        }
    }

    fn write(&mut self) {
        if !self.intact || self.held == self.last_written {
            self.dirty_since = None;
            return;
        }
        match self.write_file() {
            Ok(()) => {
                self.last_written = self.held.clone();
                self.dirty_since = None;
                self.write_failed = false;
            }
            Err(error) => {
                if !self.write_failed {
                    soyeht_platform::log::failure("desktop.composer_drafts_not_saved", &error);
                    self.write_failed = true;
                }
            }
        }
    }

    fn write_file(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.held)?;
        // Never create the directory: a late write after uninstall must not recreate profile data.
        write_atomic(&self.directory.join(FILE), &bytes, WriteMode::OwnerOnly)
    }
}

fn keep_valid(map: BTreeMap<String, String>) -> BTreeMap<String, String> {
    map.into_iter()
        .filter(|(_, text)| !text.is_empty() && text.len() <= PROMPT_BYTES)
        .take(MAX_DRAFTS)
        .collect()
}

fn join_queued(queued: &[String]) -> Option<String> {
    let mut iter = queued.iter().filter(|text| !text.is_empty());
    let mut joined = iter.next()?.clone();
    for next in iter {
        joined = returned_text(&joined, next);
    }
    Some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;
    use std::path::Path;

    fn dir(name: &str) -> PathBuf {
        let path = scratch(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// A folder, the drafts of a first run that keeps them there, and the time it starts at.
    fn first_run(name: &str) -> (PathBuf, KeptDrafts, Instant) {
        let directory = dir(name);
        let kept = KeptDrafts::load(directory.clone());
        (directory, kept, Instant::now())
    }

    /// What the next run of the app puts in the composer of `pane`.
    fn next_run(directory: &Path, pane: &str) -> Option<String> {
        KeptDrafts::load(directory.to_path_buf()).take_restored(pane)
    }

    #[test]
    fn a_text_comes_back_in_a_new_instance() {
        let (directory, mut kept, now) = first_run("kept-roundtrip");
        kept.sync([("p1", "hello world")], now);
        kept.flush();

        let mut next = KeptDrafts::load(directory.clone());
        assert_eq!(next.take_restored("p1").as_deref(), Some("hello world"));
        assert_eq!(next.take_restored("p1"), None);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn nothing_is_written_before_500_ms_and_it_is_after() {
        let directory = dir("kept-debounce");
        let start = Instant::now();
        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync([("p1", "typing")], start);
        kept.tick(start + Duration::from_millis(499));
        assert!(!directory.join(FILE).exists());

        kept.tick(start + DEBOUNCE);
        assert!(directory.join(FILE).exists());
        let mut next = KeptDrafts::load(directory.clone());
        assert_eq!(next.take_restored("p1").as_deref(), Some("typing"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unopened_panes_text_is_written_again() {
        let (directory, mut first, now) = first_run("kept-unopened");
        first.sync([("p1", "one"), ("p2", "two")], now);
        first.flush();

        let mut second = KeptDrafts::load(directory.clone());
        assert_eq!(second.take_restored("p1").as_deref(), Some("one"));
        second.sync([("p1", "one edited")], now);
        second.flush();

        let mut third = KeptDrafts::load(directory.clone());
        assert_eq!(third.take_restored("p1").as_deref(), Some("one edited"));
        assert_eq!(third.take_restored("p2").as_deref(), Some("two"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_gone_panes_text_leaves_the_file() {
        let (directory, mut first, now) = first_run("kept-gone");
        first.sync([("kept", "stay"), ("gone", "bye")], now);
        first.flush();

        let mut second = KeptDrafts::load(directory.clone());
        second.prune(["kept"], now);
        second.flush();

        let mut third = KeptDrafts::load(directory.clone());
        assert_eq!(third.take_restored("kept").as_deref(), Some("stay"));
        assert_eq!(third.take_restored("gone"), None);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unreadable_file_stays_until_something_new_is_typed() {
        let directory = dir("kept-corrupt");
        let file = directory.join(FILE);
        fs::write(&file, "{not json").unwrap();
        let now = Instant::now();

        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync([], now);
        kept.prune(["p1"], now);
        kept.tick(now + Duration::from_secs(1));
        kept.flush();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{not json");

        kept.sync([("p1", "fresh")], now + Duration::from_secs(2));
        kept.flush();
        let mut next = KeptDrafts::load(directory.clone());
        assert_eq!(next.take_restored("p1").as_deref(), Some("fresh"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_missing_directory_is_not_created() {
        let directory = scratch("kept-missing-dir");
        assert!(!directory.exists());
        let now = Instant::now();

        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync([("p1", "hello")], now);
        kept.flush();
        assert!(!directory.exists());
    }

    #[test]
    fn a_text_over_the_limit_is_not_written() {
        let directory = dir("kept-limit");
        let now = Instant::now();
        let over = "a".repeat(PROMPT_BYTES + 1);
        let at_limit = "b".repeat(PROMPT_BYTES);

        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync([("big", over.as_str()), ("ok", at_limit.as_str())], now);
        kept.flush();

        let mut next = KeptDrafts::load(directory.clone());
        assert_eq!(next.take_restored("big"), None);
        assert_eq!(next.take_restored("ok").as_deref(), Some(at_limit.as_str()));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_same_content_is_not_written_twice() {
        let directory = dir("kept-same");
        let file = directory.join(FILE);
        let now = Instant::now();

        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync([("p1", "same")], now);
        kept.flush();

        // Replace the file on disk: an equal write must be skipped, leaving the marker intact.
        fs::write(&file, "sentinel").unwrap();
        kept.sync([("p1", "same")], now + Duration::from_secs(1));
        kept.tick(now + Duration::from_secs(2));
        kept.flush();
        assert_eq!(fs::read_to_string(&file).unwrap(), "sentinel");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn at_most_100_texts_are_written() {
        let directory = dir("kept-cap");
        let now = Instant::now();
        let entries: Vec<(String, String)> = (0..120)
            .map(|n| (format!("p{n:03}"), format!("text {n}")))
            .collect();

        let mut kept = KeptDrafts::load(directory.clone());
        kept.sync(entries.iter().map(|(k, v)| (k.as_str(), v.as_str())), now);
        kept.flush();

        let saved: BTreeMap<String, String> =
            serde_json::from_str(&fs::read_to_string(directory.join(FILE)).unwrap()).unwrap();
        assert_eq!(saved.len(), MAX_DRAFTS);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_in_flight_prompt_stays_until_taken() {
        let (directory, mut kept, now) = first_run("kept-inflight");
        kept.sync([("p1", "hello")], now);
        kept.flush();

        kept.sent("p1", "hello".into(), now);
        kept.sync([("p1", "")], now);
        kept.flush();
        assert_eq!(next_run(&directory, "p1").as_deref(), Some("hello"));

        kept.taken("p1", "typed in another way", now);
        kept.flush();
        assert_eq!(next_run(&directory, "p1").as_deref(), Some("hello"));

        kept.taken("p1", "hello", now);
        kept.flush();
        assert_eq!(next_run(&directory, "p1"), None);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn messages_that_come_back_are_kept_once_and_one_still_on_its_way_stays() {
        let (directory, mut kept, now) = first_run("kept-returned");
        for text in ["one", "two", "three"] {
            kept.sent("p1", text.into(), now);
        }
        kept.returned("p1", "one\n\ntwo", "one\n\ntwo\n\nnewer", now);
        kept.flush();
        let mut next = KeptDrafts::load(directory.clone());
        let held = next.take_restored("p1");
        assert_eq!(held.as_deref(), Some("three\n\none\n\ntwo\n\nnewer"));

        // They failed in another order than they were sent.
        kept.taken("p1", "three", now);
        kept.sent("p1", "four".into(), now);
        kept.sent("p1", "five".into(), now);
        kept.returned("p1", "five\n\nfour", "five\n\nfour", now);
        assert!(kept.in_flight.is_empty());
        fs::remove_dir_all(directory).unwrap();
    }
}
