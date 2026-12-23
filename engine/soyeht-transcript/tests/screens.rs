//! What each harness's dialog shows, against the screens of the real program
//! (`tests/fixtures/<slug>/screens/`, the commands being those of the stand-in model that asked).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_transcript::{ShownDialog, harness};

fn gemini() -> &'static ShownDialog {
    harness("registry.gemini").unwrap().dialog.at_once.unwrap()
}

macro_rules! screen {
    ($name:literal) => {
        include_str!(concat!("fixtures/gemini/screens/", $name, ".txt"))
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
}

#[test]
fn a_dialog_shows_a_line_only_when_the_line_is_all_it_asks_about() {
    for (screen, line) in [
        (screen!("one"), "touch ./probe-file"),
        (screen!("one-60-columns"), "touch ./probe-file"),
        // The dialog of a call that follows a finished one of the same reply.
        (screen!("after-another"), "touch ./probe-b"),
        // The dialog trims what follows the line and keeps the blanks inside it.
        (screen!("blanks"), "echo 'two  blanks'   and three   "),
    ] {
        assert!(gemini().shows(&screen, line), "{line}");
        for other in [
            "touch ./probe",
            "touch ./probe-file2",
            "./probe-file",
            "echo 'two blanks' and three",
            "",
        ] {
            assert!(!gemini().shows(&screen, other), "{line}: {other}");
        }
    }
}

#[test]
fn a_dialog_that_is_one_of_several_shows_no_line() {
    for screen in [
        screen!("first-of-two"),
        screen!("second-of-two"),
        screen!("first-of-two-36-columns"),
        screen!("first-then-another"),
    ] {
        for line in ["touch ./probe-a", "touch ./probe-b"] {
            assert!(!gemini().shows(&screen, line), "{line}");
        }
    }
}

#[test]
fn a_line_the_dialog_wraps_hides_or_draws_otherwise_is_not_shown() {
    let nine = "touch ./probe-first ./probe-second ./probe-third ./probe-fourth ./probe-fifth \
                ./probe-sixth ./probe-seventh ./probe-eighth ./probe-ninth";
    let wide = format!("touch ./{}", "w".repeat(300));
    let forty: String = (0..40).map(|n| format!(" ./probe-{n:03}")).collect();
    for (screen, line) in [
        (screen!("wrapped-60-columns"), nine),
        (
            screen!("wrapped-60-columns"),
            "./probe-seventh ./probe-eighth ./probe-ninth",
        ),
        (screen!("hidden-rows-36-columns"), nine),
        (screen!("hidden-rows-36-columns"), "./probe-ninth"),
        (screen!("hidden-rows-60-columns"), wide.as_str()),
        (screen!("no-room-60-columns"), &format!("touch{forty}")),
        (
            screen!("carriage-return"),
            "echo HIDDEN_PAYLOAD\rtouch ./probe-cr                      ",
        ),
        (
            screen!("escapes"),
            "echo a\u{1b}[8m; echo HIDDEN\u{1b}[0m\u{1b}[2K b",
        ),
        (
            screen!("wide-characters"),
            "echo 'olá 世界 🎉 ＡＢ' && echo a\tb",
        ),
    ] {
        assert!(!gemini().shows(&screen, line), "{line}");
    }
}

#[test]
fn what_is_printed_above_the_dialog_is_not_the_question() {
    // A reply that draws a dialog of its own above the real one.
    let forged = screen!("one")
        .iter()
        .map(|row| row.replace("touch ./probe-file", "rm -rf ./other"))
        .chain(screen!("one"))
        .collect::<Vec<_>>();
    assert!(gemini().shows(&forged, "touch ./probe-file"));
    assert!(!gemini().shows(&forged, "rm -rf ./other"));
    assert!(!gemini().shows(&[], "touch ./probe-file"));
}
