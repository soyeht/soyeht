//! Every harness listed in `HARNESSES` has fixtures, and its decoder gives what they say.
//!
//! A fixture is `tests/fixtures/<slug>/<name>.jsonl` (synthetic lines, no real conversation) and
//! `<name>.expected.json`: `{"ignored": N, "items": [...]}`, the items of the whole page with
//! their `seq`. Run with `UPDATE_FIXTURES=1` to write the expected files, and read the diff.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_transcript::{HARNESSES, Tail, View};
use std::{fs, path::PathBuf};

fn fixtures_of(slug: &str) -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(slug);
    let mut found: Vec<PathBuf> = fs::read_dir(&folder)
        .unwrap_or_else(|_| panic!("harness `{slug}` has no fixtures folder"))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_harness_decoder_gives_what_its_fixtures_say() {
    for harness in HARNESSES {
        let fixtures = fixtures_of(harness.slug);
        assert!(
            !fixtures.is_empty(),
            "harness `{}` has no fixture",
            harness.slug
        );
        for record in fixtures {
            let mut tail = Tail::new(record.clone(), harness.decoder);
            let mut view = View::default();
            let step = tail.poll().unwrap();
            assert!(!step.more && !step.reset && !step.earlier);
            view.apply(step.drafts, step.ignored, step.reset, step.earlier);
            let page = view.page(None, None);
            let got = json!({"ignored": page.ignored, "items": page.items});
            let expected_path = record.with_extension("expected.json");
            if std::env::var_os("UPDATE_FIXTURES").is_some() {
                fs::write(
                    &expected_path,
                    serde_json::to_string_pretty(&got).unwrap() + "\n",
                )
                .unwrap();
            }
            let expected: Value = serde_json::from_slice(
                &fs::read(&expected_path)
                    .unwrap_or_else(|_| panic!("{} has no expected file", record.display())),
            )
            .unwrap();
            assert_eq!(got, expected, "{}", record.display());
        }
    }
}

#[test]
fn every_harness_is_found_by_its_session_name_only() {
    for harness in HARNESSES {
        let home = std::env::temp_dir().join(format!(
            "soyeht-transcript-home-{}-{}",
            std::process::id(),
            harness.slug
        ));
        // Not there at all, and a name that would leave the folder: no record, no error.
        assert!(
            (harness.locate)(&home, "11111111-2222-3333-4444-555555555555")
                .unwrap()
                .is_none()
        );
        assert!(
            (harness.locate)(&home, "../../etc/passwd")
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn a_harness_answers_only_the_tools_of_the_dialog_it_was_seen_to_show() {
    for (id, shell) in [
        ("registry.gemini", 2),
        ("registry.cursor", 0),
        ("registry.antigravity-acp", 0),
    ] {
        let harness = soyeht_transcript::harness(id).unwrap();
        assert!(harness.answers("Bash").is_empty(), "{id}");
        assert_eq!(harness.answers("run_shell_command").len(), shell, "{id}");
    }
}

#[test]
fn a_user_message_without_text_gives_no_empty_bubble() {
    let cases = [
        (
            "registry.codex-acp",
            json!({"type": "response_item", "payload": {
                "type": "message", "role": "user",
                "content": [{"type": "input_image", "image_url": "data:image/png;base64,AA=="}]
            }}),
        ),
        (
            "registry.claude-acp",
            json!({"type": "user", "uuid": "u1", "message": {"role": "user", "content": ""}}),
        ),
        (
            "registry.claude-acp",
            json!({"type": "user", "uuid": "u2", "message": {
                "role": "user",
                "content": [{"type": "image", "source": {}}, {"type": "text", "text": "  "}]
            }}),
        ),
    ];
    for (id, record) in cases {
        let mut decoder = (soyeht_transcript::harness(id).unwrap().decoder)();
        let mut drafts = Vec::new();
        assert!(decoder.record(0, &record, &mut drafts), "{id}");
        assert!(drafts.is_empty(), "{id}");
    }
}
