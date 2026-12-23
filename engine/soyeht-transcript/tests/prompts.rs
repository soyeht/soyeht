//! Where each harness waits for a message, against the screens of the real program
//! (`tests/fixtures/<slug>/prompts/`), and against every screen of its dialogs
//! (`tests/fixtures/<slug>/screens/`), where nothing may be typed.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_transcript::{HARNESSES, ShownPrompt, harness};
use std::{collections::BTreeMap, fs, path::PathBuf};

/// What a screen is to a message: nothing may be typed into it, the input prompt takes one, or the
/// prompt is also empty with no turn said to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Refused,
    Takes,
    Rests,
}

fn prompt(slug: &str) -> &'static ShownPrompt {
    let harness = HARNESSES.iter().find(|harness| harness.slug == slug);
    harness.unwrap().prompt.shown.unwrap()
}

/// The screens of `slug` in `folder`, by name, as rows.
fn screens(slug: &str, folder: &str) -> BTreeMap<String, Vec<String>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fs::read_dir(path.join(slug).join(folder))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let rows = fs::read_to_string(path).unwrap();
            (name, rows.lines().map(str::to_owned).collect())
        })
        .collect()
}

fn read(prompt: &ShownPrompt, rows: &[String]) -> Screen {
    match (prompt.takes(rows), prompt.rests(rows)) {
        (_, true) => Screen::Rests,
        (true, false) => Screen::Takes,
        (false, false) => Screen::Refused,
    }
}

#[test]
fn every_screen_of_a_prompt_is_read_as_what_it_shows() {
    use Screen::{Refused, Rests, Takes};
    let claude: &[(&str, Screen)] = &[
        ("after-turn", Rests),
        ("after-turn-36-columns", Rests),
        ("draft", Takes),
        ("draft-36-columns", Takes),
        ("failed", Rests),
        // An interrupt before the reply's first word puts the message back in the line.
        ("interrupted-restored", Takes),
        ("manual-mode", Rests),
        ("model-menu", Refused),
        ("model-menu-36-columns", Refused),
        ("start", Rests),
        ("start-36-columns", Rests),
        // A dialog at the start that no hook tells.
        ("startup-notice", Refused),
        ("trust", Refused),
        ("working", Takes),
        ("working-36-columns", Takes),
    ];
    let codex: &[(&str, Screen)] = &[
        ("after-turn", Rests),
        ("draft", Takes),
        ("draft-36-columns", Takes),
        ("failed", Rests),
        ("interrupted", Rests),
        ("model-menu", Refused),
        ("model-menu-36-columns", Refused),
        ("plan-mode", Rests),
        ("start", Rests),
        ("start-36-columns", Rests),
        ("trust", Refused),
        ("trust-36-columns", Refused),
        ("working", Takes),
        ("working-36-columns", Takes),
    ];
    for (slug, expected) in [("claude", claude), ("codex", codex)] {
        let screens = screens(slug, "prompts");
        assert_eq!(
            screens.keys().map(String::as_str).collect::<Vec<_>>(),
            expected.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            "{slug}: every screen says what it is"
        );
        for (name, expected) in expected {
            let got = read(prompt(slug), &screens[*name]);
            assert_eq!(got, *expected, "{slug}: {name}");
        }
    }
}

#[test]
fn no_screen_of_a_dialog_takes_a_message() {
    for slug in ["claude", "codex"] {
        let screens = screens(slug, "screens");
        assert!(screens.len() > 15, "{slug}: the dialogs were read");
        for (name, rows) in screens {
            assert!(!prompt(slug).takes(&rows), "{slug}: {name}");
            assert!(!prompt(slug).holds(&rows), "{slug}: {name}");
        }
    }
}

/// Once the message is in the line, a number at its start is its own, not a choice of a dialog.
#[test]
fn a_pasted_message_that_starts_with_a_number_is_still_in_the_line() {
    for (slug, rows) in [
        (
            "claude",
            &[
                "● Done.",
                "",
                "────────────── a-named-session ──",
                "❯\u{a0}1. fix the test",
                "",
                "  2. run it",
                "─────────────────────────────────",
                "  ⏵⏵ auto mode on (shift+tab to cycle)",
            ][..],
        ),
        (
            "codex",
            &[
                "• Done.",
                "",
                "› 1. fix the test",
                "  2. run it",
                "",
                "  a-model default · /work",
                "  ? for shortcuts",
            ][..],
        ),
    ] {
        let rows: Vec<String> = rows.iter().map(|row| (*row).to_owned()).collect();
        assert!(prompt(slug).holds(&rows), "{slug}");
        // Before anything is pasted such a line is taken for the choice a dialog highlights.
        assert!(!prompt(slug).takes(&rows), "{slug}");
    }
}

#[test]
fn only_a_prompt_that_was_seen_is_typed_into() {
    for id in ["registry.claude-acp", "registry.codex-acp"] {
        let harness = harness(id).unwrap();
        assert!(harness.prompt.bracketed_paste && harness.prompt.shown.is_some());
    }
    for harness in HARNESSES {
        assert_eq!(
            harness.prompt.shown.is_some(),
            harness.prompt.bracketed_paste,
            "{}",
            harness.id
        );
    }
    // An empty screen shows no prompt.
    let blank = vec![String::new(); 10];
    assert!(!prompt("claude").takes(&blank) && !prompt("codex").takes(&blank));
}
