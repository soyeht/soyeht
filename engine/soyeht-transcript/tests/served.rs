//! A harness that keeps its conversation in a server is read through a listing of its newest
//! messages: the decoder gives what the fixtures say, and a listing read again gives only what
//! changed.
//!
//! A fixture is `tests/fixtures/<slug>/<name>.json` (a synthetic page, no real conversation) and
//! `<name>.expected.json`: `{"ignored": N, "items": [...]}`. Run with `UPDATE_FIXTURES=1` to write
//! the expected files, and read the diff.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_protocol::{RenderedItemKind, ToolStatus};
use soyeht_transcript::{Listing, SERVED, View, served};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

const SESSION: &str = "ses_0190aaaabbbbccccddddeeeeff";

fn listing(program: &str) -> Listing {
    served("registry.opencode")
        .unwrap()
        .listing(
            PathBuf::from(program),
            search_path(),
            harness_folder(),
            SESSION,
        )
        .unwrap()
}

/// The folder the harness of these listings runs in.
fn harness_folder() -> PathBuf {
    std::env::temp_dir()
}

/// The environment the listing's program starts with here: only the search path its script needs.
fn search_path() -> BTreeMap<OsString, OsString> {
    std::env::var_os("PATH")
        .map(|path| ("PATH".into(), path))
        .into_iter()
        .collect()
}

/// A page of the server: the messages given oldest first, listed newest first.
fn page(oldest_first: &[Value]) -> Vec<u8> {
    let newest_first: Vec<&Value> = oldest_first.iter().rev().collect();
    serde_json::to_vec(&json!({"data": newest_first, "cursor": {}})).unwrap()
}

fn user(id: &str, text: &str) -> Value {
    json!({"id": id, "type": "user", "text": text, "files": [], "time": {"created": 1}})
}

fn reply(id: &str, status: &str) -> Value {
    json!({"id": id, "type": "assistant", "time": {"created": 2}, "content": [
        {"type": "text", "text": "Working on it."},
        {"type": "tool", "id": "call_one", "name": "bash",
         "state": {"status": status, "input": {"command": "ls"}}}
    ]})
}

/// Compares `got` with the `.expected.json` beside the fixture, which `UPDATE_FIXTURES` writes first.
fn says_what_the_fixture_expects(body: &Path, got: &Value) {
    let expected_path = body.with_extension("expected.json");
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        let text = format!("{}\n", serde_json::to_string_pretty(got).unwrap());
        fs::write(&expected_path, text).unwrap();
    }
    let text = fs::read_to_string(&expected_path)
        .unwrap_or_else(|_| panic!("{} has no expected file", body.display()));
    let expected = serde_json::from_str::<Value>(&text).unwrap();
    assert_eq!(*got, expected, "{}", body.display());
}

/// What the view holds after the steps, as the local ids and the status of each call.
fn held(view: &View) -> Vec<(String, Option<ToolStatus>)> {
    view.page(None, None)
        .items
        .into_iter()
        .map(|item| (item.local_id, item.tool.map(|tool| tool.status)))
        .collect()
}

#[test]
fn the_fixtures_of_every_served_harness_give_what_they_say() {
    for harness in SERVED {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(harness.slug);
        let mut bodies: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap_or_else(|_| panic!("harness `{}` has no fixtures folder", harness.slug))
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
                    && !path.to_string_lossy().ends_with(".expected.json")
            })
            .collect();
        bodies.sort();
        assert!(
            !bodies.is_empty(),
            "harness `{}` has no fixture",
            harness.slug
        );
        for body in bodies {
            let mut source = harness
                .listing(
                    PathBuf::from("unused"),
                    BTreeMap::new(),
                    harness_folder(),
                    SESSION,
                )
                .unwrap();
            let step = source.read(&fs::read(&body).unwrap());
            assert!(!step.reset && !step.more);
            let mut view = View::default();
            view.apply(step.drafts, step.ignored, step.reset, step.earlier);
            let page = view.page(None, None);
            let got = json!({"ignored": page.ignored, "items": page.items});
            says_what_the_fixture_expects(&body, &got);
        }
    }
}

#[test]
fn a_listing_read_again_decodes_only_the_messages_that_changed() {
    let mut source = listing("unused");
    let mut view = View::default();
    let mut messages = vec![user("msg_1", "Run it"), reply("msg_2", "running")];
    let first = source.read(&page(&messages));
    assert_eq!(first.drafts.len(), 3);
    view.apply(first.drafts, first.ignored, first.reset, first.earlier);
    assert_eq!(held(&view).len(), 3);
    let seq = view.last_seq();

    // Nothing changed: nothing to apply, and no version moves.
    let same = source.read(&page(&messages));
    assert!(same.drafts.is_empty() && same.ignored == 0 && !same.reset);

    // The call ended and a message was added: the reply and the new message are decoded, the first
    // message is not.
    messages[1] = reply("msg_2", "completed");
    messages.push(user("msg_3", "Thanks"));
    let next = source.read(&page(&messages));
    assert!(!next.reset);
    let ids: Vec<&str> = next
        .drafts
        .iter()
        .filter_map(|draft| match draft {
            soyeht_transcript::Draft::User { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["msg_3"]);
    view.apply(next.drafts, next.ignored, next.reset, next.earlier);
    assert!(view.last_seq() > seq);
    let held = held(&view);
    assert_eq!(
        held[2],
        ("call_one".to_owned(), Some(ToolStatus::Completed))
    );
    assert_eq!(held.len(), 4);
    assert_eq!(
        view.page(None, None).items[3].kind,
        RenderedItemKind::UserMessage
    );
}

/// The local ids of the page the view gives, in the order a client draws them.
fn drawn(view: &View) -> Vec<String> {
    let mut items = view.page(None, None).items;
    items.sort_by_key(|item| item.order.parse::<u64>().unwrap());
    items.into_iter().map(|item| item.local_id).collect()
}

#[test]
fn a_reply_that_gains_a_block_after_a_later_message_is_drawn_in_its_place() {
    let mut source = listing("unused");
    let mut view = View::default();
    let mut messages = vec![user("msg_1", "Start"), reply("msg_2", "running")];
    let step = source.read(&page(&messages));
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    // The reply grows while it is the newest message: the new block is added at the end.
    messages[1]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "text", "text": "More."}));
    let step = source.read(&page(&messages));
    assert!(!step.reset);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);

    // A message queued while it streams, and then the reply goes on: its next block belongs before
    // the queued message, which the listing has after it.
    messages.push(user("msg_3", "Queued"));
    let step = source.read(&page(&messages));
    assert!(!step.reset);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    messages[1]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "text", "text": "And then."}));
    let step = source.read(&page(&messages));
    assert!(step.reset);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    assert_eq!(
        drawn(&view),
        [
            "msg_1", "msg_2#0", "call_one", "msg_2#2", "msg_2#3", "msg_3"
        ]
    );
    // Read again with nothing new: nothing moves.
    let again = source.read(&page(&messages));
    assert!(again.drafts.is_empty() && !again.reset);
}

#[test]
fn a_reply_that_loses_a_block_resets_the_view() {
    let mut source = listing("unused");
    let mut view = View::default();
    let mut messages = vec![user("msg_1", "Hi"), reply("msg_2", "completed")];
    let first = source.read(&page(&messages));
    view.apply(first.drafts, first.ignored, first.reset, first.earlier);
    assert_eq!(drawn(&view), ["msg_1", "msg_2#0", "call_one"]);

    messages[1]["content"].as_array_mut().unwrap().pop();
    let edited = source.read(&page(&messages));
    assert!(edited.reset);
    view.apply(edited.drafts, edited.ignored, edited.reset, edited.earlier);
    assert_eq!(drawn(&view), ["msg_1", "msg_2#0"]);
}

#[test]
fn a_message_that_went_away_or_a_window_that_moved_past_everything_starts_the_view_again() {
    let mut source = listing("unused");
    let messages = vec![
        user("msg_1", "One"),
        user("msg_2", "Two"),
        user("msg_3", "Three"),
    ];
    assert!(!source.read(&page(&messages)).reset);

    // The conversation was rewound to before the second message and went on another way.
    let rewound = vec![messages[0].clone(), user("msg_4", "Four")];
    let step = source.read(&page(&rewound));
    assert!(step.reset);
    assert_eq!(step.drafts.len(), 2);

    // More messages than one window held arrived between two steps: no message is in common.
    let far: Vec<Value> = (10..10 + 31)
        .map(|number| user(&format!("msg_{number}"), "later"))
        .collect();
    let step = source.read(&page(&far));
    assert!(step.reset && step.earlier);
    assert_eq!(step.drafts.len(), 30);
}

#[test]
fn what_is_not_a_listing_is_counted_once_until_a_listing_comes() {
    let mut source = listing("unused");
    for body in ["not json", "{\"data\": 3}", "{}"] {
        // Counted when the answers turn bad, not at every poll after it.
        let first = source.read(body.as_bytes());
        assert!(first.drafts.is_empty() && first.ignored <= 1);
        let again = source.read(body.as_bytes());
        assert!(again.drafts.is_empty() && again.ignored == 0);
        // A listing ends the condition, and the next bad answer is counted again.
        source.read(&page(&[user("msg_1", "Hello")]));
        assert_eq!(source.read(body.as_bytes()).ignored, 1);
        source.read(&page(&[user("msg_1", "Hello")]));
    }
}

#[test]
fn a_session_id_that_could_name_a_path_has_no_listing() {
    let opencode = served("registry.opencode").unwrap();
    for bad in ["", "../etc", "ses/1", "ses 1", "ses?limit=9"] {
        let listing = opencode.listing(
            PathBuf::from("unused"),
            BTreeMap::new(),
            harness_folder(),
            bad,
        );
        assert!(listing.is_none());
    }
}

/// A program that is a shell script: `script` runs with the arguments the listing gave, which it
/// also writes to the file `args` of the returned folder, beside a `page.json` of one message.
#[cfg(unix)]
fn fake_program(script: &str) -> (PathBuf, PathBuf) {
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicU32, Ordering},
    };
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "soyeht-transcript-served-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join("fake-harness");
    let record = format!("printf '%s' \"$*\" > '{}'\n", folder.join("args").display());
    fs::write(&program, format!("#!/bin/sh\n{record}{script}\n")).unwrap();
    fs::write(folder.join("page.json"), page(&[user("msg_1", "Hello")])).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    (folder, program)
}

#[cfg(unix)]
#[test]
fn poll_runs_the_program_and_reads_its_output() {
    let (folder, program) = fake_program("cat \"$(dirname \"$0\")/page.json\"");

    let mut source = listing(program.to_str().unwrap());
    let step = source.poll().unwrap();
    assert_eq!(step.drafts.len(), 1);
    let args = fs::read_to_string(folder.join("args")).unwrap();
    assert_eq!(
        args,
        format!("api GET /api/session/{SESSION}/message?limit=30&order=desc")
    );

    // A program that is not there cannot read anything, which is not the same as a session that
    // is not there yet.
    let missing = listing(folder.join("absent").to_str().unwrap())
        .poll()
        .unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::Unsupported);
    // A program that fails is one the caller reports.
    let (_, failing) = fake_program("exit 3");
    assert!(listing(failing.to_str().unwrap()).poll().is_err());
}

#[cfg(unix)]
fn batch(range: std::ops::RangeInclusive<usize>) -> Vec<Value> {
    range.map(|n| user(&format!("msg_{n}"), "hi")).collect()
}

#[cfg(unix)]
#[test]
fn a_page_too_big_is_asked_again_for_half_as_many_messages_and_the_smaller_number_is_kept() {
    // Pages of 30 and 15 messages are over the budget; 7 fit.
    let (folder, program) = fake_program(
        "case \"$*\" in *limit=30*|*limit=15*) head -c 5000000 /dev/zero | tr '\\0' x;; \
         *) cat \"$(dirname \"$0\")/page.json\";; esac",
    );
    fs::write(folder.join("page.json"), page(&batch(1..=7))).unwrap();
    let mut source = listing(program.to_str().unwrap());
    let step = source.poll().unwrap();
    assert_eq!(step.drafts.len(), 7);
    assert!(step.earlier);
    let args = fs::read_to_string(folder.join("args")).unwrap();
    assert!(args.contains("limit=7&"), "{args}");
    // The smaller number is kept: the next poll asks for 7 at once.
    source.poll().unwrap();
    assert!(
        fs::read_to_string(folder.join("args"))
            .unwrap()
            .contains("limit=7&")
    );
}

#[cfg(unix)]
#[test]
fn halving_the_limit_does_not_claim_earlier_history_when_the_view_holds_everything() {
    let (folder, program) = fake_program(
        "dir=\"$(dirname \"$0\")\"; \
         case \"$*\" in *limit=30*) [ -f \"$dir/big\" ] && \
         head -c 5000000 /dev/zero | tr '\\0' x && exit 0;; esac; \
         cat \"$dir/page.json\"",
    );
    let mut source = listing(program.to_str().unwrap());
    let mut view = View::default();

    // First poll: 20 messages (< 30), so the whole conversation is in the view.
    fs::write(folder.join("page.json"), page(&batch(1..=20))).unwrap();
    let step = source.poll().unwrap();
    assert!(!step.earlier);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    assert!(!view.page(None, None).earlier);

    // Adding msg_21 makes limit=30 too big; halving to 15 returns msg_7..=msg_21, which overlaps
    // what was already seen so the view still holds msg_1..=msg_21.
    fs::write(folder.join("big"), b"").unwrap();
    fs::write(folder.join("page.json"), page(&batch(7..=21))).unwrap();
    let step = source.poll().unwrap();
    assert!(!step.reset && !step.earlier);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    assert!(!view.page(None, None).earlier);
    assert_eq!(drawn(&view).len(), 21);

    // Rewinding to 3 messages (< 15) resets the view and keeps earlier false on subsequent polls.
    fs::write(folder.join("page.json"), page(&batch(1..=3))).unwrap();
    let step = source.poll().unwrap();
    assert!(step.reset && !step.earlier);
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    assert!(!view.page(None, None).earlier);
    let again = source.poll().unwrap();
    assert!(!again.reset && !again.earlier);
    view.apply(again.drafts, again.ignored, again.reset, again.earlier);
    assert!(!view.page(None, None).earlier);
}

#[cfg(unix)]
#[test]
fn the_program_starts_with_the_environment_it_is_given_and_nothing_else() {
    let (folder, program) = fake_program(
        "printf '%s|%s' \"$ONLY\" \"$CARGO_MANIFEST_DIR\" > \"$(dirname \"$0\")/environment\"; \
         cat \"$(dirname \"$0\")/page.json\"",
    );
    let mut environment = search_path();
    environment.insert("ONLY".into(), "this".into());
    let mut source = served("registry.opencode")
        .unwrap()
        .listing(program, environment, harness_folder(), SESSION)
        .unwrap();
    source.poll().unwrap();
    // The variable this test's own process has is not handed on.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let seen = fs::read_to_string(folder.join("environment")).unwrap();
    assert_eq!(seen, "this|");
}

#[cfg(unix)]
#[test]
fn the_program_runs_in_the_folder_of_the_harness_and_still_lists_once_that_folder_is_gone() {
    // The script leaves a mark in the folder it runs in, when that is the harness's.
    let (folder, program) = fake_program(
        "[ \"$(basename \"$PWD\")\" = work ] && touch ran-here; cat \"$(dirname \"$0\")/page.json\"",
    );
    let work = folder.join("work");
    fs::create_dir(&work).unwrap();
    let mut source = served("registry.opencode")
        .unwrap()
        .listing(program, search_path(), work.clone(), SESSION)
        .unwrap();
    source.poll().unwrap();
    assert!(work.join("ran-here").is_file());
    fs::remove_dir_all(&work).unwrap();
    assert_eq!(source.poll().unwrap().ignored, 0);
}

#[cfg(unix)]
#[test]
fn a_server_that_answers_with_an_error_is_told_apart_by_its_http_status() {
    let answer = |status: &str| {
        let (_, program) = fake_program(&format!("echo 'HTTP {status}' >&2; echo '{{}}'; exit 1"));
        listing(program.to_str().unwrap()).poll()
    };
    // Not there yet: the pane has no conversation until the harness makes it.
    assert_eq!(
        answer("404 Not Found").unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    // Not ready now (the service is starting): the view stays as it was and is asked for again.
    for status in ["503 Service Unavailable", "429 Too Many Requests"] {
        assert_eq!(
            answer(status).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    // Anything else is one the caller reports.
    assert!(answer("401 Unauthorized").is_err());
}

#[test]
fn a_session_id_of_the_server_is_a_session_id() {
    assert!(soyeht_transcript::is_session_id(SESSION));
}

#[test]
fn an_unknown_block_in_an_opencode_reply_does_not_drop_the_rest() {
    let mut source = listing("unused");
    let message = json!({
        "id": "msg_1", "type": "assistant", "time": {"created": 2},
        "content": [
            {"type": "text", "text": "Before."},
            {"type": "patch", "files": ["a.rs"]},
            {"type": "text", "text": "After."}
        ]
    });
    let step = source.read(&page(&[message]));
    assert_eq!(step.ignored, 1);
    let ids: Vec<_> = step.drafts.iter().filter_map(|d| d.item_id()).collect();
    assert_eq!(ids, ["msg_1#0", "msg_1#2"]);
}

#[test]
fn an_opencode_user_message_without_text_gives_no_empty_bubble() {
    let mut source = listing("unused");
    let image_only = json!({
        "id": "msg_1", "type": "user", "text": "", "files": [{"path": "a.png"}],
        "time": {"created": 1}
    });
    let step = source.read(&page(&[image_only]));
    assert!(step.drafts.is_empty() && step.ignored == 0);
}
