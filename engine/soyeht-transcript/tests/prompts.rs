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
    // The `-ruled` ones, the hooks' question and the slash menu are of 0.179.0.
    let codex: &[(&str, Screen)] = &[
        ("after-turn", Rests),
        ("after-turn-ruled", Rests),
        ("draft", Takes),
        ("draft-36-columns", Takes),
        ("draft-ruled", Takes),
        ("failed", Rests),
        ("hooks-trust", Refused),
        ("interrupted", Rests),
        ("model-menu", Refused),
        ("model-menu-36-columns", Refused),
        ("plan-mode", Rests),
        ("slash-menu", Takes),
        ("start", Rests),
        ("start-36-columns", Rests),
        ("start-ruled", Rests),
        ("trust", Refused),
        ("trust-36-columns", Refused),
        ("working", Takes),
        ("working-36-columns", Takes),
        ("working-ruled", Takes),
    ];
    let agy: &[(&str, Screen)] = &[
        ("accept-edits-mode", Takes),
        ("after-turn", Rests),
        ("cleared", Rests),
        ("draft", Takes),
        ("draft-36-columns", Takes),
        ("file-menu", Refused),
        ("help", Refused),
        ("help-36-columns", Refused),
        ("interrupted", Rests),
        ("model-menu", Refused),
        ("model-menu-36-columns", Refused),
        ("pasted", Takes),
        ("pasted-long", Takes),
        ("permission", Refused),
        // Its placeholder is grey, which only the engine sees and takes out.
        ("plan-mode", Takes),
        ("question", Refused),
        ("shell-mode", Refused),
        ("slash-menu", Refused),
        ("slash-menu-36-columns", Refused),
        ("start", Takes),
        ("start-36-columns", Takes),
        ("trust", Refused),
        ("working", Takes),
        ("working-36-columns", Takes),
        ("working-draft", Takes),
    ];
    for (slug, expected) in [("claude", claude), ("codex", codex), ("agy", agy)] {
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
            assert!(!prompt(slug).holds(&rows, "yes"), "{slug}: {name}");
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
        assert!(
            prompt(slug).holds(&rows, "1. fix the test\n2. run it"),
            "{slug}"
        );
        // Such a line that is not the message, or before anything is pasted, is taken for the
        // choice a dialog highlights.
        assert!(!prompt(slug).holds(&rows, "yes"), "{slug}");
        assert!(!prompt(slug).takes(&rows), "{slug}");
    }
}

/// What the message itself says is not what the program says of its turn.
#[test]
fn a_pasted_message_that_names_the_words_of_a_turn_runs_none() {
    for (slug, screen) in [("claude", "start"), ("agy", "after-turn")] {
        let prompt = prompt(slug);
        let mut rows = screens(slug, "prompts").remove(screen).unwrap();
        let at = rows.iter().rposition(|row| row.starts_with(prompt.mark));
        let at = at.unwrap();
        rows[at] = format!("{} say what this means:", prompt.mark);
        rows.insert(at + 1, format!("  \"{}\"", prompt.working[0]));
        assert!(!prompt.works(&rows), "{slug}");
        rows.push(prompt.working[0].to_owned());
        assert!(prompt.works(&rows), "{slug}");
        // Under the rules nothing is the message's, though it says the same.
        assert!(prompt.works_holding(&rows, prompt.working[0]), "{slug}");
    }
}

#[test]
fn only_a_prompt_that_was_seen_is_typed_into() {
    for id in [
        "registry.claude-acp",
        "registry.codex-acp",
        "registry.antigravity-acp",
    ] {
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

fn rows(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// A message the person sent before is drawn as the input line is. What stands under it is not the
/// prompt's: history, or a list drawn over the input line with a footer the engine does not know.
#[test]
fn a_message_of_the_history_is_not_taken_for_the_input_line() {
    let after = &screens("codex", "prompts")["after-turn"];
    let line = after.iter().rposition(|row| row.starts_with('›')).unwrap();
    // The recorded screen cut above its input line: the reply stands under the message.
    let history = after[..line].to_vec();
    assert!(history.iter().any(|row| row.starts_with("› ")));
    assert!(!prompt("codex").takes(&history));
    for under in [
        "• Done.",
        "  a model\n  another model\n  a third one\n\n  tab to choose",
        "\n  a model\n  another model\n  a third one\n  tab to choose",
    ] {
        let screen = rows(&format!("› scenario-one\n\n{under}"));
        assert!(!prompt("codex").takes(&screen), "{under}");
    }
    // A message of two paragraphs is the line's only as the message looked for, the footer under
    // it or none.
    for under in ["\n\n  a-model default · /work\n  ? for shortcuts", ""] {
        let pasted = rows(&format!("› one\n\n  two\n  three\n  four{under}"));
        assert!(
            prompt("codex").holds(&pasted, "one\n\ntwo\nthree\nfour"),
            "{under}"
        );
        assert!(!prompt("codex").takes(&pasted), "{under}");
        assert!(!prompt("codex").holds(&pasted, "yes"), "{under}");
    }
}

/// The engine does not type while the screen says a turn runs, so the words of a reply must not
/// say it.
#[test]
fn a_turn_is_said_to_run_by_the_program_and_not_by_what_a_reply_says() {
    for slug in ["claude", "codex"] {
        for (name, rows) in screens(slug, "prompts") {
            let running = name.starts_with("working");
            assert_eq!(prompt(slug).works(&rows), running, "{slug}: {name}");
        }
    }
    let reply =
        rows("● Press esc to interrupt.\n  * Loading…\n\n──────\n❯\u{a0}\n──────\n  auto mode on");
    assert!(!prompt("claude").works(&reply));
}
