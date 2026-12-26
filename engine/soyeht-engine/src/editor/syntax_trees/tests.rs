//! A key stores its text and answers; the parse it asks for runs off the Core lock, one at a time
//! for each file, and its tree is taken only for the text it was made of.

use super::{
    KEPT_TREES, MOST_PARSES, PARSE, READ_WAIT, job_key, next_due, page_of, parse_off_the_lock,
    trees_to_keep,
};
use crate::{
    dispatch::Outcome,
    editor::{
        test_fixture::EditorFixture,
        test_support::{Fixture, Gate},
    },
    hooks::Hooks,
    offload::Background,
};
use serde_json::{Value, json};
use soyeht_editor::{PARSED_TEXT_BYTES, SyntaxDocument};
use soyeht_platform::testing::load_scaled;
use soyeht_protocol::EditorLanguage;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// Sees every parse of an open file, holds it at a gate and says how long it may take.
#[derive(Default)]
struct Parses {
    gate: Gate,
    seen: AtomicUsize,
    under_the_lock: AtomicBool,
    budget: Mutex<Option<Duration>>,
}

impl Parses {
    fn seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }

    fn allow(&self, budget: Option<Duration>) {
        *self.budget.lock().unwrap() = budget;
    }
}

impl Hooks for Parses {
    fn before_disk_work(&self, work: &str) {
        if work == PARSE {
            self.seen.fetch_add(1, Ordering::SeqCst);
            if soyeht_process::forbidden().is_some() {
                self.under_the_lock.store(true, Ordering::SeqCst);
            }
            self.gate.pass();
        }
    }

    fn syntax_budget(&self, engine: Duration) -> Duration {
        self.budget.lock().unwrap().unwrap_or(engine)
    }

    fn pause_editor_autosave(&self) -> bool {
        true
    }
}

/// `main.rs`, open with its colors, in an engine whose jobs run on threads of their own.
struct Rig {
    fixture: Fixture,
    parses: Arc<Parses>,
}

const TEXT: &str = "fn main() {}\nconst END: &str = \"end\";\n";

impl Rig {
    async fn open(text: &str) -> Self {
        let mut fixture = Fixture::open(text).await;
        let parses = Arc::new(Parses::default());
        fixture.core.hooks = parses.clone();
        fixture.core.background = Background::default();
        Self { fixture, parses }
    }

    /// The request as the server makes it: on a thread that holds the Core lock.
    fn ask(&mut self, method: &str, params: Value) -> Outcome {
        let request = json!({"jsonrpc":"2.0","id":7_000,"method":method,"params":params});
        let connection = self.fixture.connection.clone();
        let _held = soyeht_process::forbid("Core");
        self.fixture.core.dispatch(&connection, request).unwrap()
    }

    fn revision(&self) -> String {
        let file = self.fixture.core.editor.stored(&self.fixture.file_id);
        file.unwrap().revision.to_string()
    }

    /// Types `text` before everything else and gives the reply, which waits for nothing.
    fn key(&mut self, text: &str) -> Value {
        let start = json!({"line":0,"column":0});
        let params = json!({
            "fileId":self.fixture.file_id,"baseRevision":self.revision(),
            "author":{"actor":{"role":"human_local","client":"editor-test"},"name":"you"},
            "edits":[{"range":{"start":start,"end":start},"text":text}],
            "idempotencyKey":Uuid::new_v4().to_string()
        });
        let Outcome::Reply(reply) = self.ask("file.write", params) else {
            panic!("a key waits for something")
        };
        reply
    }

    fn ask_page(&mut self) -> Outcome {
        let params = json!({"fileId":self.fixture.file_id,"fromLine":0,"lineCount":20});
        self.ask("file.read", params)
    }

    /// The answer of a request that waits, with its waits made while no lock is held.
    fn answer(&mut self, outcome: Outcome) -> Value {
        let Outcome::Offload(offload) = outcome else {
            panic!("the request waited for nothing")
        };
        let Ok(Outcome::Reply(reply)) = offload.run_inline(&mut self.fixture.core) else {
            panic!("the request was refused")
        };
        reply
    }

    fn tick(&mut self) {
        let _held = soyeht_process::forbid("Core");
        self.fixture.core.apply_background();
        self.fixture.core.advance_editor().unwrap();
    }

    fn running(&self) -> bool {
        let key = job_key(&self.fixture.file_id);
        self.fixture.core.background.is_active(&key)
    }

    /// Whether the colors there are, if any, are those of an older text.
    fn is_behind(&self) -> bool {
        let item = &self.fixture.core.editor.open[&self.fixture.file_id];
        item.syntax.wants_tree()
    }

    /// Ticks until `done` holds.
    fn tick_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + load_scaled(Duration::from_secs(5));
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(2));
            self.tick();
        }
    }

    /// The words of the page that have a color, as `word:kind`. A color outside the text of its
    /// line fails here.
    fn colors(page: &Value) -> Vec<String> {
        let mut found = Vec::new();
        for line in page["lines"].as_array().unwrap() {
            let text: Vec<u16> = line["text"].as_str().unwrap().encode_utf16().collect();
            for span in line["highlights"].as_array().unwrap() {
                let column = |name: &str| span[name].as_u64().unwrap() as usize;
                let word = &text[column("startColumn")..column("endColumn")];
                let kind = span["kind"].as_str().unwrap();
                found.push(format!("{}:{kind}", String::from_utf16(word).unwrap()));
            }
        }
        found
    }
}

#[tokio::test]
async fn keys_typed_during_a_parse_answer_at_once_and_cause_one_more() {
    let mut rig = Rig::open(TEXT).await;
    rig.parses.gate.arm();
    let first = rig.key("/* 😀\n");
    assert_eq!(first["file"]["lineCount"], 4, "{first}");
    rig.tick();
    rig.parses.gate.wait_for_visitors(1);
    for key in ["a", "b", "c", "d", "*/ "] {
        rig.key(key);
        rig.tick();
    }
    assert_eq!(rig.parses.seen(), 1, "one parse at a time");

    // A page asked for now waits a moment for the colors, off the lock, and is given the older
    // ones, moved with the text.
    let started = Instant::now();
    let asked = rig.ask_page();
    let page = rig.answer(asked);
    assert!(started.elapsed() >= READ_WAIT);
    assert_eq!(page["lines"][0]["text"], "*/ dcba/* 😀");
    let moved = Rig::colors(&page);
    assert!(moved.contains(&"fn:keyword".to_owned()), "{moved:?}");
    assert!(moved.contains(&"end:string".to_owned()), "{moved:?}");

    rig.parses.gate.release();
    rig.tick_until("the parse of the last text never came", |rig| {
        !rig.is_behind()
    });
    assert_eq!(rig.parses.seen(), 2, "one parse for the five keys");
    assert!(!rig.parses.under_the_lock.load(Ordering::SeqCst));
    let Outcome::Reply(page) = rig.ask_page() else {
        panic!("a page whose colors are there waits for nothing")
    };
    let text = format!("*/ dcba/* 😀\n{TEXT}");
    let fresh = page_of(text.into(), EditorLanguage::Rust, 0, 20).unwrap();
    assert_eq!(page["lines"], json!(fresh));
    rig.tick_until("the older trees were never let go of", |rig| {
        rig.fixture.core.editor.retired_trees.is_empty()
    });
}

#[tokio::test]
async fn the_tree_of_an_older_text_is_dropped() {
    let mut rig = Rig::open(TEXT).await;
    rig.parses.gate.arm();
    rig.key("x");
    rig.tick();
    rig.parses.gate.wait_for_visitors(1);
    let key = job_key(&rig.fixture.file_id);
    let parse = rig.fixture.core.background.done_of(&key).unwrap();
    rig.key("// ");

    rig.parses.gate.release();
    assert!(parse.wait(load_scaled(Duration::from_secs(5))));
    rig.parses.gate.hold_again();
    rig.tick();

    assert!(rig.is_behind(), "the tree is of a text that is gone");
    rig.parses.gate.wait_for_visitors(2);
    rig.parses.gate.release();
    rig.tick_until("the newest text was never parsed", |rig| !rig.is_behind());
    assert_eq!(rig.parses.seen(), 2);
}

/// Long enough for a parse to look at the time it has.
fn long_text() -> String {
    format!("{TEXT}{}", "fn another() { call(1); }\n".repeat(500))
}

fn due_in(rig: &Rig) -> Option<Duration> {
    let editor = &rig.fixture.core.editor;
    let now = rig.fixture.core.now_ms();
    let due = editor.tree_times().map(|(_, due)| due - now).min()?;
    Some(Duration::from_millis(due.try_into().unwrap()))
}

#[tokio::test]
async fn a_parse_out_of_time_is_given_up_until_the_file_is_left_alone() {
    let mut rig = Rig::open(&long_text()).await;
    rig.parses.allow(Some(Duration::ZERO));
    rig.key("x");
    // The key asked for the tick, and the tick for the parse.
    let mut next = crate::tick_due::Next::default();
    let now = rig.fixture.core.now_ms();
    rig.fixture.core.editor_due(&mut next, now);
    assert_eq!(next.soonest(), Some(Duration::ZERO));

    let given_up = |rig: &mut Rig, attempts: usize| {
        let deadline = Instant::now() + load_scaled(Duration::from_secs(5));
        while rig.running() {
            assert!(Instant::now() < deadline, "the parse never ended");
            thread::sleep(Duration::from_millis(2));
            rig.fixture.core.apply_background();
        }
        assert_eq!(rig.parses.seen(), attempts);
        let records = std::mem::take(&mut rig.fixture.core.editor.records);
        records.iter().map(|line| line.json()).collect::<String>()
    };
    rig.tick();
    let said = given_up(&mut rig, 1);
    assert!(said.contains("engine.editor_syntax_given_up"), "{said}");
    assert!(said.contains("out_of_time"), "{said}");
    assert!(!said.contains("main.rs"), "a path in the log: {said}");
    let Outcome::Reply(page) = rig.ask_page() else {
        panic!("a page waits for a parse that is not coming")
    };
    assert!(Rig::colors(&page).is_empty());

    // Each key puts the next try off.
    assert_eq!(due_in(&rig), Some(Duration::from_secs(2)));
    rig.fixture.at(2_500);
    rig.key("y");
    rig.tick();
    assert_eq!(rig.parses.seen(), 1);
    assert_eq!(due_in(&rig), Some(Duration::from_secs(2)));

    // Left alone it has a longer time, and when that is over too only another text is worth a try.
    rig.fixture.at(4_500);
    rig.tick();
    given_up(&mut rig, 2);
    assert_eq!(due_in(&rig), None);
    assert!(matches!(rig.ask_page(), Outcome::Reply(_)));

    // A parse that ends in time brings the colors back, and typing asks at once again.
    rig.parses.allow(None);
    rig.key("z");
    assert_eq!(due_in(&rig), Some(Duration::from_secs(4)));
    rig.fixture.at(8_500);
    rig.tick();
    rig.tick_until("the colors never came back", |rig| !rig.is_behind());
    rig.key("w");
    assert_eq!(due_in(&rig), Some(Duration::ZERO));
}

/// A parse that found no end says nothing about the text that took the place of its own.
#[tokio::test]
async fn a_parse_out_of_time_for_a_text_that_is_gone_takes_nothing_from_the_new_one() {
    let mut rig = Rig::open(&long_text()).await;
    rig.parses.allow(Some(Duration::ZERO));
    rig.parses.gate.arm();
    let end_parse = |rig: &mut Rig| {
        let running = rig
            .fixture
            .core
            .background
            .done_of(&job_key(&rig.fixture.file_id));
        rig.parses.gate.release();
        assert!(running.unwrap().wait(load_scaled(Duration::from_secs(5))));
        rig.parses.gate.hold_again();
        rig.fixture.core.apply_background();
    };
    rig.key("x");
    rig.tick();
    rig.parses.gate.wait_for_visitors(1);
    rig.key("y");
    end_parse(&mut rig);
    // The key typed meanwhile keeps the colors that moved with it.
    let Outcome::Reply(page) = rig.ask_page() else {
        panic!("a page waits for a parse that is not coming")
    };
    assert!(Rig::colors(&page).contains(&"end:string".to_owned()));
    assert_eq!(due_in(&rig), Some(Duration::from_secs(2)));

    // The longer time is not enough either, but the file was replaced and read meanwhile.
    let later = rig.fixture.core.now_ms() + 2_000;
    rig.fixture.at(later);
    rig.tick();
    rig.parses.gate.wait_for_visitors(2);
    let mut file = rig.fixture.core.editor.open_files().next().unwrap().clone();
    file.draft_text = Some(TEXT.to_owned().into());
    rig.fixture.core.editor.replace(file, later);
    let asked = rig.ask_page();
    drop(asked);
    end_parse(&mut rig);
    assert!(due_in(&rig).is_some(), "the new text is never parsed");
}

#[tokio::test]
async fn a_read_after_a_revert_does_not_parse_under_the_lock() {
    let mut fixture = Fixture::open(TEXT).await;
    // The first save makes a version to go back to.
    fixture.type_at(2_000, 0, 0, "pub ");
    fixture.at(3_000);
    fixture.core.advance_editor().unwrap();
    let file_id = fixture.file_id.clone();
    let versions = fixture.core.store.file_history(&file_id, None, 5).unwrap();
    let version = versions.items[0].version_id.clone();
    fixture.type_at(4_000, 0, 0, "struct A;\n");
    let parses = Arc::new(Parses::default());
    fixture.core.hooks = parses.clone();
    fixture.core.background = Background::default();
    let mut rig = Rig { fixture, parses };

    rig.parses.gate.arm();
    let params = json!({"fileId":file_id,"baseRevision":rig.revision(),"versionId":version,
        "idempotencyKey":"revert"});
    assert!(matches!(rig.ask("file.revert", params), Outcome::Reply(_)));
    let asked = rig.ask_page();
    rig.parses.gate.wait_for_visitors(1);
    // The request has given the lock back, and its parse still waits.
    assert!(rig.running());
    rig.parses.gate.release();
    let page = rig.answer(asked);
    assert_eq!(page["lines"][0]["text"], "pub fn main() {}");
    assert!(!rig.parses.under_the_lock.load(Ordering::SeqCst));
    rig.tick_until("the version was never parsed", |rig| !rig.is_behind());

    // A page of the version itself is parsed by its own request, and leaves the open text's tree.
    let params = json!({"fileId":file_id,"fromLine":0,"lineCount":20,"source":"history",
        "versionId":version});
    let asked = rig.ask("file.read", params);
    let page = rig.answer(asked);
    let colors = Rig::colors(&page);
    assert!(colors.contains(&"end:string".to_owned()), "{colors:?}");
    assert_eq!(rig.parses.seen(), 1);
}

/// The files `file-0.rs` and on, each with colors to show.
async fn many_files(count: usize) -> (EditorFixture, Vec<String>) {
    let names: Vec<_> = (0..count).map(|file| format!("file-{file}.rs")).collect();
    let files: Vec<_> = names.iter().map(|name| (name.as_str(), TEXT)).collect();
    let mut fixture = EditorFixture::new(&files).await;
    let ids = names.iter().map(|name| {
        let opened = fixture.open(name, false);
        opened["file"]["fileId"].as_str().unwrap().to_owned()
    });
    let ids = ids.collect();
    (fixture, ids)
}

fn with_trees(fixture: &EditorFixture, files: &[String]) -> Vec<bool> {
    let has_tree = |file: &String| fixture.core.editor.open[file].syntax.has_tree();
    files.iter().map(has_tree).collect()
}

#[tokio::test]
async fn only_the_files_last_used_keep_their_trees() {
    let (mut fixture, files) = many_files(KEPT_TREES + 2).await;
    let mut kept = vec![true; files.len()];
    kept[..2].fill(false);
    assert_eq!(with_trees(&fixture, &files), kept);

    // Read again, the first is parsed again, and the one unused for longest makes room.
    let page = fixture.read(&files[0]);
    assert!(Rig::colors(&page).contains(&"fn:keyword".to_owned()));
    (kept[0], kept[2]) = (true, false);
    assert_eq!(with_trees(&fixture, &files), kept);

    let half = PARSED_TEXT_BYTES / 2;
    assert_eq!(trees_to_keep([half, half, 1].into_iter()), 2);
    assert_eq!(trees_to_keep([PARSED_TEXT_BYTES, 1].into_iter()), 1);
}

#[tokio::test]
async fn a_few_parses_run_at_once_and_the_others_follow() {
    let (mut fixture, files) = many_files(MOST_PARSES + 2).await;
    let parses = Arc::new(Parses::default());
    fixture.core.hooks = parses.clone();
    fixture.core.background = Background::default();
    parses.gate.arm();
    for file in &files {
        let read = json!({"jsonrpc":"2.0","id":1,"method":"file.read",
            "params":{"fileId":file,"fromLine":0,"lineCount":1}});
        fixture
            .core
            .editor
            .open
            .get_mut(file)
            .unwrap()
            .syntax
            .forget();
        let connection = fixture.connection.clone();
        let asked = fixture.core.dispatch(&connection, read).unwrap();
        assert!(
            matches!(asked, Outcome::Offload(_)),
            "it waits for room too"
        );
    }
    parses.gate.wait_for_visitors(MOST_PARSES);
    fixture.core.advance_editor().unwrap();
    assert_eq!(parses.seen(), MOST_PARSES);
    let mut next = crate::tick_due::Next::default();
    next_due(&fixture.core, &mut next, 1_000);
    assert_eq!(next.soonest(), None, "the end of a job kicks the tick");

    parses.gate.release();
    let deadline = Instant::now() + load_scaled(Duration::from_secs(5));
    while with_trees(&fixture, &files).contains(&false) {
        assert!(Instant::now() < deadline, "a file was left without colors");
        thread::sleep(Duration::from_millis(2));
        fixture.core.apply_background();
        fixture.core.advance_editor().unwrap();
    }
    assert_eq!(parses.seen(), files.len());
}

/// An agent may change a file again and again whose tab nobody looks at.
#[tokio::test]
async fn a_text_nobody_reads_is_not_parsed() {
    let mut rig = Rig::open(TEXT).await;
    for change in 0..3 {
        let mut file = rig.fixture.core.editor.open_files().next().unwrap().clone();
        file.disk_text = format!("fn change_{change}() {{}}\n").into();
        rig.fixture.core.editor.replace(file, 1_000);
        rig.tick();
    }
    assert_eq!((rig.parses.seen(), due_in(&rig)), (0, None));
    let held = &rig.fixture.core.editor.open[&rig.fixture.file_id];
    assert!(held.syntax.document.is_none(), "not even its lines are");
    let asked = rig.ask_page();
    let page = rig.answer(asked);
    assert!(Rig::colors(&page).contains(&"fn:keyword".to_owned()));
    assert_eq!(rig.parses.seen(), 1);
}

#[tokio::test]
async fn the_first_page_of_a_file_has_its_colors_when_they_are_ready_soon() {
    let mut rig = Rig::open(TEXT).await;
    let open = |rig: &mut Rig| {
        let params = json!({"workspaceId":rig.fixture.workspace_id,"path":"main.rs",
            "idempotencyKey":Uuid::new_v4().to_string()});
        rig.ask("file.open", params)
    };
    let Outcome::Reply(reply) = open(&mut rig) else {
        panic!("the colors of an open file are there")
    };
    let first = Rig::colors(&reply["viewport"]);
    assert!(first.contains(&"fn:keyword".to_owned()), "{first:?}");

    // Its tree on the way, the page waits a moment for it and no longer.
    rig.parses.gate.arm();
    rig.key("\n");
    let file_id = rig.fixture.file_id.clone();
    let held = rig.fixture.core.editor.open.get_mut(&file_id).unwrap();
    held.syntax.forget();
    let asked = open(&mut rig);
    let reply = rig.answer(asked);
    assert!(rig.running());
    assert!(Rig::colors(&reply["viewport"]).is_empty());
    assert_eq!(reply["viewport"]["lines"][1]["text"], "fn main() {}");
    let asked = open(&mut rig);
    rig.parses.gate.release();
    let reply = rig.answer(asked);
    assert_eq!(Rig::colors(&reply["viewport"]), first);
}

#[test]
fn a_parse_is_refused_on_a_thread_that_holds_the_lock() {
    let parse = || {
        let mut document = SyntaxDocument::new(TEXT, EditorLanguage::Rust);
        parse_off_the_lock(document.parse().unwrap(), Duration::MAX)
    };
    assert!(parse().unwrap().is_some());
    let _held = soyeht_process::forbid("Core");
    assert!(parse().is_err());
}
