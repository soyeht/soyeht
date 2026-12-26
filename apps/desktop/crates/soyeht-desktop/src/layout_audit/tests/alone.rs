//! A move whose other computer is no machine of the window, ended from the pane it left.

use super::{settled_moves_window, shown, shows};
use crate::move_ui;

/// The computer the moves went to is no machine of the window: the record says so and offers the
/// release in place of "Bring it back", the banner only the cancel, and the release asks first.
/// Return leaves the session as it is, and no key goes through the question to the composer that still
/// has the keyboard.
pub(super) fn a_move_with_no_computer_to_ask_is_ended_from_its_pane() -> Result<(), String> {
    use soyeht_protocol::client_policy as words;
    let mut window = settled_moves_window()?;
    window.update(|wb, _, cx| {
        wb.computers.others.clear();
        cx.notify();
    })?;
    let panes = shown(&mut window)?;
    window.update(|wb, _, cx| move_ui::release(wb, "codex", cx))?;
    let question = shown(&mut window)?;
    // The composer of another pane still has the keyboard, and a message that was not sent.
    let mut composer = None;
    window.update(|wb, window, cx| {
        let field = wb.composer_field("aria", cx);
        field.update(cx, |field, cx| field.replace("draft", cx));
        wb.focus_input("aria", window, cx);
        composer = Some(field);
    })?;
    window.settled()?;
    let mut asks = Vec::new();
    for key in ["x", "enter"] {
        window.press(key)?;
        window.update(|wb, _, cx| {
            let field = composer.as_ref().map(|field| field.read(cx).draft().text());
            asks.push((wb.moving.is_some(), field == Some("draft")));
        })?;
    }
    let expected = [
        (&panes, "is not in this window", true),
        (&panes, words::MOVE_FORCE, true),
        (&panes, words::MOVE_BRING_BACK, false),
        (&panes, words::MOVE_CANCEL_MOVE, true),
        (&panes, words::MOVE_FINISH, false),
        (&question, "it is still running there.", true),
        (&question, words::MOVE_RELEASE_KEEP, true),
        (&question, words::MOVE_FORCE, true),
    ];
    let wrong: Vec<_> = expected
        .iter()
        .filter(|(frame, text, there)| shows(frame, text) != *there)
        .map(|(_, text, there)| (text, there))
        .collect();
    if wrong.is_empty() && asks == [(true, true), (false, true)] {
        return Ok(());
    }
    Err(format!(
        "no computer to ask: {wrong:?}, {asks:?}: {panes:?} {question:?}"
    ))
}
