//! Finding a record by its session name, and following it while it grows.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_protocol::limits::{RENDERED_VIEW_LINE_BYTES, RENDERED_VIEW_READ_BYTES};
use soyeht_transcript::{Tail, View, harness};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

fn folder(name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "soyeht-transcript-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn claude_code_is_found_in_the_folder_of_its_working_directory_by_the_exact_name() {
    let home = folder("claude");
    let record = home.join(format!(".claude/projects/-work-app/{SESSION}.jsonl"));
    write(&record, "{}\n");
    // Another session, and a name that only contains this one, are not it.
    write(&home.join(".claude/projects/-work-app/other.jsonl"), "{}\n");
    write(
        &home.join(format!(".claude/projects/-work-app/x{SESSION}.jsonl")),
        "{}\n",
    );
    let claude = harness("registry.claude-acp").unwrap();
    let found = (claude.locate)(&home, SESSION).unwrap().unwrap();
    assert!(found.ends_with(format!("{SESSION}.jsonl")));
    assert!(
        (claude.locate)(&home, "0190aaaa-bbbb-cccc-dddd-000000000000")
            .unwrap()
            .is_none()
    );
}

#[test]
fn codex_is_found_in_its_dated_folders_by_the_thread_id() {
    let home = folder("codex");
    write(
        &home.join(format!(
            ".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-{SESSION}.jsonl"
        )),
        "{}\n",
    );
    write(
        &home.join(".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-other.jsonl"),
        "{}\n",
    );
    let codex = harness("registry.codex-acp").unwrap();
    assert!((codex.locate)(&home, SESSION).unwrap().is_some());
    assert!(
        (codex.locate)(&home, "0190aaaa-bbbb-cccc-dddd-000000000000")
            .unwrap()
            .is_none()
    );
}

#[test]
fn cursor_is_found_in_the_folder_of_its_chat_by_the_chat_id() {
    let home = folder("cursor");
    let chat = home
        .join(".cursor")
        .join("projects")
        .join("work-app")
        .join("agent-transcripts")
        .join(SESSION);
    write(&chat.join(format!("{SESSION}.jsonl")), "{}\n");
    write(&chat.join("notes.jsonl"), "{}\n");
    let cursor = harness("registry.cursor").unwrap();
    let found = (cursor.locate)(&home, SESSION).unwrap().unwrap();
    assert!(found.ends_with(format!("{SESSION}/{SESSION}.jsonl")));
    assert!(
        (cursor.locate)(&home, "0190aaaa-bbbb-cccc-dddd-000000000000")
            .unwrap()
            .is_none()
    );
}

#[test]
fn gemini_is_found_by_the_short_id_of_its_name_and_the_whole_id_of_its_header() {
    let home = folder("gemini");
    let header = |session: &str| format!("{{\"sessionId\":\"{session}\",\"projectHash\":\"h\"}}\n");
    let name = "session-2026-12-01T10-00-0190aaaa.jsonl";
    write(
        &home.join(".gemini/tmp/app/chats").join(name),
        &header(SESSION),
    );
    let gemini = harness("registry.gemini").unwrap();
    let found = (gemini.locate)(&home, SESSION).unwrap().unwrap();
    assert!(found.ends_with(name));
    // Another session with no file, and a record whose header names another session.
    assert!(
        (gemini.locate)(&home, "0190bbbb-0000-0000-0000-000000000000")
            .unwrap()
            .is_none()
    );
    let twin = "0190aaaa-0000-0000-0000-000000000000";
    assert!((gemini.locate)(&home, twin).unwrap().is_none());
    // A session that shares the 8 characters is not found through the other's file; when the two
    // files meet, the lookup gives none rather than the wrong record.
    write(&home.join(".gemini/tmp/zz/chats").join(name), &header(twin));
    assert!((gemini.locate)(&home, SESSION).unwrap().is_none());
    assert!((gemini.locate)(&home, twin).unwrap().is_some());
}

#[test]
fn the_antigravity_cli_is_found_in_either_product_folder_by_the_conversation_id() {
    let home = folder("agy");
    let record = ".system_generated/logs/transcript.jsonl";
    // The record of the newer product folder, a conversation of the older one, and the other
    // file of a conversation that is not the record.
    write(
        &home.join(format!(".gemini/antigravity/brain/{SESSION}/{record}")),
        "{}\n",
    );
    let older = "0190aaaa-bbbb-cccc-dddd-eeeeffff0002";
    write(
        &home.join(format!(".gemini/antigravity-cli/brain/{older}/{record}")),
        "{}\n",
    );
    let other = "0190aaaa-bbbb-cccc-dddd-eeeeffff0003";
    write(
        &home.join(format!(
            ".gemini/antigravity/brain/{other}/.system_generated/logs/transcript_full.jsonl"
        )),
        "{}\n",
    );
    let agy = harness("registry.antigravity-acp").unwrap();
    assert!((agy.locate)(&home, SESSION).unwrap().is_some());
    assert!((agy.locate)(&home, older).unwrap().is_some());
    assert!((agy.locate)(&home, other).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn a_record_that_is_a_link_out_of_the_harness_folder_is_not_read() {
    let home = folder("link");
    let outside = home.join("elsewhere.jsonl");
    write(&outside, "{}\n");
    let folder = home.join(".claude/projects/-work-app");
    fs::create_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&outside, folder.join(format!("{SESSION}.jsonl"))).unwrap();
    assert!(
        (harness("registry.claude-acp").unwrap().locate)(&home, SESSION)
            .unwrap()
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_an_error_and_a_missing_one_is_not() {
    use std::os::unix::fs::PermissionsExt;
    let home = folder("unreadable");
    let claude = harness("registry.claude-acp").unwrap();
    // No `.claude` at all: the harness has not run here.
    assert!((claude.locate)(&home, SESSION).unwrap().is_none());
    let projects = home.join(".claude/projects");
    fs::create_dir_all(&projects).unwrap();
    fs::set_permissions(&projects, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = (claude.locate)(&home, SESSION);
    fs::set_permissions(&projects, fs::Permissions::from_mode(0o755)).unwrap();
    // A process that is not stopped by the mode (root) reads it, and then there is nothing to say.
    if fs::read_dir(&projects).is_ok() && denied.is_ok() {
        return;
    }
    assert_eq!(
        denied.unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );

    let agy = harness("registry.antigravity-acp").unwrap();
    let brain = home.join(".gemini/antigravity/brain");
    fs::create_dir_all(&brain).unwrap();
    fs::set_permissions(&brain, fs::Permissions::from_mode(0o000)).unwrap();
    let agy_denied = (agy.locate)(&home, SESSION);
    fs::set_permissions(&brain, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        agy_denied.unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
}

fn claude_tail(path: PathBuf) -> Tail {
    Tail::new(path, harness("registry.claude-acp").unwrap().decoder)
}

fn user_line(id: &str) -> String {
    format!(
        "{{\"type\":\"user\",\"uuid\":\"{id}\",\"message\":{{\"role\":\"user\",\"content\":\"{id}\"}}}}\n"
    )
}

#[test]
fn a_tail_gives_only_what_was_written_since_and_waits_for_the_end_of_a_line() {
    let path = folder("grow").join("s.jsonl");
    write(&path, &user_line("a"));
    let mut tail = claude_tail(path.clone());
    assert_eq!(tail.poll().unwrap().drafts.len(), 1);
    assert!(tail.poll().unwrap().drafts.is_empty());

    // Half a line is not a line yet.
    let line = user_line("b");
    let (first, rest) = line.split_at(20);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(first.as_bytes()).unwrap();
    let step = tail.poll().unwrap();
    assert!(step.drafts.is_empty() && step.ignored == 0);
    file.write_all(rest.as_bytes()).unwrap();
    assert_eq!(tail.poll().unwrap().drafts.len(), 1);
}

#[test]
fn a_tail_starts_at_the_newest_bytes_of_a_long_record_and_says_there_is_earlier() {
    let path = folder("long").join("s.jsonl");
    let mut text = String::new();
    while text.len() < RENDERED_VIEW_READ_BYTES + 1000 {
        text.push_str(&user_line("old"));
    }
    text.push_str(&user_line("newest"));
    write(&path, &text);
    let mut tail = claude_tail(path);
    let step = tail.poll().unwrap();
    assert!(step.earlier && !step.reset);
    assert_eq!(step.ignored, 0);
    let mut view = View::default();
    view.apply(step.drafts, step.ignored, step.reset, step.earlier);
    let page = view.page(None, Some(200));
    assert!(page.earlier);
    // The partial line the window began in was dropped, and the last line is there.
    assert_eq!(
        view.page(Some(page.last_seq - 1), None).items[0].local_id,
        "newest"
    );
}

#[test]
fn a_line_that_is_too_long_is_skipped_and_counted_and_the_next_one_is_read() {
    let path = folder("wide").join("s.jsonl");
    let mut text = "x".repeat(RENDERED_VIEW_LINE_BYTES + 10);
    text.push('\n');
    text.push_str(&user_line("after"));
    write(&path, &text);
    let step = claude_tail(path).poll().unwrap();
    assert_eq!(step.ignored, 1);
    assert_eq!(step.drafts.len(), 1);
}

#[test]
fn a_record_that_became_shorter_starts_the_view_again() {
    let path = folder("rewritten").join("s.jsonl");
    write(&path, &(user_line("a") + &user_line("b")));
    let mut tail = claude_tail(path.clone());
    assert_eq!(tail.poll().unwrap().drafts.len(), 2);
    write(&path, &user_line("c"));
    let step = tail.poll().unwrap();
    assert!(step.reset);
    assert_eq!(step.drafts.len(), 1);
}

#[test]
fn a_record_that_is_not_there_is_an_error_the_caller_reports() {
    let mut tail = claude_tail(folder("none").join("missing.jsonl"));
    assert_eq!(
        tail.poll().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[test]
fn a_record_replaced_with_one_as_long_or_longer_starts_the_view_again() {
    let path = folder("replaced").join("s.jsonl");
    write(&path, &(user_line("a1") + &user_line("b1")));
    let mut tail = claude_tail(path.clone());
    assert_eq!(tail.poll().unwrap().drafts.len(), 2);
    // Same length, different bytes.
    write(&path, &(user_line("c2") + &user_line("d2")));
    let same_len = tail.poll().unwrap();
    assert!(same_len.reset && same_len.drafts.len() == 2);
    // Longer, different bytes.
    write(
        &path,
        &(user_line("e3") + &user_line("f3") + &user_line("g3")),
    );
    let longer = tail.poll().unwrap();
    assert!(longer.reset && longer.drafts.len() == 3);
}

fn codex_user(text: &str) -> String {
    format!(
        "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"{text}\"}}]}}}}\n"
    )
}

#[test]
fn split_and_skipped_lines_keep_the_offsets_of_following_lines_exact() {
    let path = folder("offsets").join("s.jsonl");
    let first = codex_user("one");
    let second = codex_user("two");
    let (head, rest) = first.split_at(25);
    write(&path, head);
    let mut tail = Tail::new(path.clone(), harness("registry.codex-acp").unwrap().decoder);
    assert!(tail.poll().unwrap().drafts.is_empty());
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(rest.as_bytes()).unwrap();
    file.write_all(second.as_bytes()).unwrap();
    let step = tail.poll().unwrap();
    let ids: Vec<_> = step.drafts.iter().filter_map(|d| d.item_id()).collect();
    assert_eq!(ids, ["o0", &format!("o{}", first.len())]);

    // A too-long line split over two reads, then a normal line.
    let long = "x".repeat(RENDERED_VIEW_LINE_BYTES + 20);
    let (lh, lr) = long.split_at(RENDERED_VIEW_LINE_BYTES / 2);
    file.write_all(lh.as_bytes()).unwrap();
    assert!(tail.poll().unwrap().drafts.is_empty());
    let third_offset = first.len() + second.len() + long.len() + 1;
    file.write_all(format!("{lr}\n{}", codex_user("three")).as_bytes())
        .unwrap();
    let step = tail.poll().unwrap();
    assert_eq!(step.ignored, 1);
    assert_eq!(
        step.drafts[0].item_id(),
        Some(format!("o{third_offset}").as_str())
    );

    // A line begun before the read window: the next complete line still carries its file offset.
    let big = folder("offsets-window").join("s.jsonl");
    let mut text = codex_user("old").repeat(RENDERED_VIEW_READ_BYTES / first.len() + 2);
    let last_offset = text.len();
    text.push_str(&codex_user("last"));
    write(&big, &text);
    let mut tail = Tail::new(big, harness("registry.codex-acp").unwrap().decoder);
    let step = tail.poll().unwrap();
    assert!(step.earlier);
    assert_eq!(
        step.drafts.last().unwrap().item_id(),
        Some(format!("o{last_offset}").as_str())
    );
}
