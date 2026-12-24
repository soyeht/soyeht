//! The sheet of a paused move over the window: it says what stays open, it closes, and no key reaches
//! the pane under it.

use super::{
    answers_with_another, move_from, open_over, pause, remove, settled_moves_window, shown, shows,
    to_the_other,
};
use crate::{
    layout_audit::Render,
    move_ui,
    open_menu::Menu,
    shortcuts,
    workbench::machines::{self, testing},
};
use soyeht_client::{Event, machines::MachineId};
use soyeht_protocol::client_policy::PaneShortcut;

/// The computer a paused move went to is removed: the sheet says where the move stays, and that
/// adding the computer again helps only when its engine is still the one the move went to.
pub(super) fn a_pause_over_a_computer_that_left_says_what_stays_open_and_closes()
-> Result<(), String> {
    for (changed, sentence) in [
        (false, "Studio is no longer in this window."),
        (true, "The Soyeht this move went to"),
    ] {
        let (mut window, mut closed) = (settled_moves_window()?, false);
        window.update(|wb, _, cx| {
            move_from(wb, "aria", cx);
            to_the_other(wb, cx);
            let studio = wb.machines.in_view().clone();
            if changed {
                testing::tell(wb, answers_with_another("e-studio"), cx);
            }
            to_the_other(wb, cx);
            remove(wb, &studio, cx);
            pause(wb);
        })?;
        let sheet = shown(&mut window)?;
        window.update(|wb, _, cx| {
            move_ui::act(wb, move_ui::Act::Close, cx);
            closed = wb.moving.is_none();
        })?;
        if !closed || !shows(&sheet, sentence) {
            return Err(format!("closed {closed}, without {sentence:?}: {sheet:?}"));
        }
    }
    Ok(())
}

/// The machine a move starts from does not answer, and says nothing of the move: the pane's chip
/// still holds the hidden sheet, and when the move pauses the sheet
/// says that it may be closed, closes, and the machine is removed. When another engine answers there,
/// the list names the step that works, which ends the move and lets the machine go.
pub(super) fn a_paused_move_does_not_keep_a_source_that_never_answers() -> Result<(), String> {
    for is_changed in [false, true] {
        let mut window = settled_moves_window()?;
        let (mut closed, mut gone, mut studio) = (false, false, MachineId::local());
        window.update(|wb, _, cx| {
            to_the_other(wb, cx);
            studio = wb.machines.in_view().clone();
            testing::tell(wb, vec![Event::Connected(testing::snapshot("agent"))], cx);
            move_from(wb, "t", cx);
            move_ui::act(wb, move_ui::Act::Close, cx);
            let events = if is_changed {
                answers_with_another("e-studio")
            } else {
                vec![Event::Disconnected("lost".into())]
            };
            testing::tell(wb, events, cx);
        })?;
        let hidden = shown(&mut window)?;
        window.update(|wb, _, _| pause(wb))?;
        let sheet = shown(&mut window)?;
        window.update(|wb, _, cx| {
            if is_changed {
                wb.toggle_menu(Menu::Machines, cx);
                remove(wb, &studio, cx);
            } else {
                move_ui::act(wb, move_ui::Act::Close, cx);
            }
            closed = wb.moving.is_none();
        })?;
        let list = shown(&mut window)?;
        window.update(|wb, _, cx| {
            if is_changed {
                machines::confirm(wb, &studio, cx);
            }
            remove(wb, &studio, cx);
            gone = !wb.machines.has_remote();
        })?;
        let said = if is_changed {
            // The list breaks the sentence into lines, wherever the fonts of the system put them.
            shows(&[list.concat()], "began with")
        } else {
            shows(&sheet, "Studio is not answering.")
        };
        let chip = shows(&hidden, soyeht_protocol::client_policy::MOVE_TITLE);
        if (chip, said, closed, gone) != (true, true, !is_changed, true) {
            return Err(format!(
                "a source that never answers (changed {is_changed}): chip {chip}, said {said}, \
                 closed {closed}, gone {gone}: {hidden:?} {sheet:?} {list:?}"
            ));
        }
    }
    Ok(())
}

/// The person closes the sheet of a paused move, opened from the record of a pane or from a banner. What
/// its carrier says after that brings no sheet back, and the pane still shows the move.
pub(super) fn a_closed_pause_stays_closed_and_its_pane_shows_the_move() -> Result<(), String> {
    use soyeht_client::r#move::{Action, Outcome, Pause, Update};
    use soyeht_protocol::client_policy::{MOVE_BRING_BACK, MOVE_FINISH};
    for (from_record, offered) in [(true, MOVE_BRING_BACK), (false, MOVE_FINISH)] {
        let (mut window, mut states) = (settled_moves_window()?, Vec::new());
        window.update(|wb, _, cx| {
            let open = wb.state.unfinished_moves(&[], "");
            if from_record {
                move_ui::bring_back(wb, "codex", cx);
            } else if let Some(open) = open
                .iter()
                .find(|m| wb.computers.holds_other_end(m).is_some())
            {
                move_ui::decide_unfinished(wb, &open.move_id, Action::Finish, cx);
            }
            states.push(wb.moving.is_some());
            pause(wb);
            move_ui::act(wb, move_ui::Act::Close, cx);
            let (machine, outcome) = (MachineId::local(), Outcome::Paused(Pause::Nowhere));
            move_ui::hear(wb, &machine, Update::Ended { index: 0, outcome }, cx);
            states.push(wb.moving.is_some());
        })?;
        let panes = shown(&mut window)?;
        if states != [true, false] || !shows(&panes, offered) {
            return Err(format!(
                "a closed pause: {states:?}, {offered:?} in {panes:?}"
            ));
        }
    }
    Ok(())
}

/// Presses the shortcuts of "Paste" and "Close Pane", and says whether the agent pane in front took the
/// text and asks to be closed.
fn pastes_and_closes_aria(window: &mut Render) -> Result<(bool, bool), String> {
    let mut done = (false, false);
    window.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()))
    })?;
    window.press(&shortcuts::PASTE.binding())?;
    window.press(&shortcuts::pane_binding(PaneShortcut::ClosePane))?;
    window.update(|wb, _, cx| {
        let field = wb.composer_field("aria", cx);
        let pasted = field.read(cx).draft().text().contains("pasted");
        done = (pasted, wb.panes.of("aria").closing.is_some());
    })?;
    Ok(done)
}

/// Escape does what the close button of the sheet does, also when the composer under it has the
/// keyboard: it closes a sheet that has begun nothing and a paused one, and hides a running one. A
/// menu that is open closes first, and a hidden sheet leaves the key to the pane. While the sheet is
/// shown the shortcuts that paste into the pane in front and close it do neither.
pub(super) fn escape_closes_the_move_sheet_over_a_composer() -> Result<(), String> {
    for (begun, paused, menu, left) in [
        (false, false, false, None),
        (true, false, false, Some(false)),
        (true, true, false, None),
        (true, true, true, Some(true)),
    ] {
        let (mut window, mut sheet) = (settled_moves_window()?, Some(true));
        window.update(|wb, window, cx| {
            wb.focus_pane("aria", window, cx);
            open_over(wb, "aria", begun, cx);
            if paused {
                pause(wb);
            }
            if menu {
                wb.toggle_menu(Menu::Machines, cx);
            }
            wb.focus_input("aria", window, cx);
        })?;
        window.settled()?;
        let under = pastes_and_closes_aria(&mut window)?;
        window.press("escape")?;
        window.settled()?;
        window.update(|wb, window, cx| {
            sheet = wb.moving.as_ref().map(|held| held.shown);
            window.focus(&wb.focus.clone(), cx);
        })?;
        let taken = window.press("escape")?;
        // The sheet is gone or hidden now, whatever the first Escape closed.
        let after = pastes_and_closes_aria(&mut window)?;
        if sheet != left || taken != menu || under != (false, false) || after != (true, true) {
            return Err(format!(
                "Escape (begun {begun}, paused {paused}, menu {menu}) left {sheet:?}, then taken {taken}; pasted and closed under it {under:?}, after it {after:?}"
            ));
        }
    }
    Ok(())
}
