//! What a pane says of a move that happened (contract 26, section 10.2): the record the source
//! pane became, with "Open there" and "Bring it back", and the arrival on the target, with how the
//! conversation continued and what the target warned of. Flat cards of the approved interior.

use super::{Role, button, caption, card, heading};
use crate::{
    move_ui,
    theme::{Palette, pane_interior},
    views::{hint::hint, prelude::*},
};
use soyeht_client::{
    Connection,
    r#move::{Action, fill, offers},
};
use soyeht_protocol::{
    MoveSide, MoveState, Pane,
    client_policy::{MOVE_BRING_BACK, MOVE_FORCE, MOVE_NOT_IN_WINDOW, MOVE_OPEN_THERE},
};

/// The record of a pane whose session moved, and the arrival of one that came from another
/// computer; none for any other pane.
pub(super) fn move_cards(
    wb: &Workbench,
    pane: &Pane,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    if let Some(record) = wb.state.move_record(&pane.pane_id) {
        // "Bring it back" asks the computer the session went to, so it is there while that computer is
        // a machine of the window; with nobody to ask, the record offers the release and says why.
        // The window does not go from the record to the pane there yet, so "Open there" is dimmed.
        let listed = wb.computers.reaches(&record);
        let listed = listed.and_then(|index| wb.computers.others.get(index));
        let elsewhere = opens_there(&record.peer.name, listed.map(|other| &*other.listed));
        let reaches = listed.is_some();
        let answers = wb.state.connection == Connection::Connected;
        let offered = offers(&MoveSide::Source, &MoveState::Committed, reaches, answers);
        let buttons = offered.iter().map(|action| {
            let (pane_id, releases) = (pane.pane_id.clone(), *action == Action::Force);
            let (key, text) = if releases {
                ("move-release", MOVE_FORCE)
            } else {
                ("move-bring-back", MOVE_BRING_BACK)
            };
            button(id(key, &pane.pane_id), Role::Secondary, text, palette).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    if releases {
                        move_ui::release(this, &pane_id, cx);
                    } else {
                        move_ui::bring_back(this, &pane_id, cx);
                    }
                },
            ))
        });
        let why = offered.contains(&Action::Force).then(|| {
            let line = fill(MOVE_NOT_IN_WINDOW, &[("machine", &record.peer.name)]);
            caption(palette.secondary, line)
        });
        let open_there = button(
            id("move-open-there", &pane.pane_id),
            Role::Secondary,
            MOVE_OPEN_THERE,
            palette,
        )
        .opacity(pane_interior::DISABLED_OPACITY)
        .tooltip(hint(elsewhere, palette));
        return Some(
            card(pane_interior::COMPACT_SPACING, palette)
                .child(heading(Icon::ArrowRightCircle, palette.ink, record.text))
                .children(why)
                .child(
                    row()
                        .gap(px(pane_interior::COMPACT_SPACING))
                        .justify_end()
                        .children(buttons)
                        .child(open_there),
                )
                .into_any_element(),
        );
    }
    let arrival = wb.state.move_arrival(&pane.pane_id, &arrived_on(wb))?;
    Some(
        card(pane_interior::COMPACT_SPACING, palette)
            .child(heading(Icon::ArrowRightCircle, palette.ink, arrival.marker))
            .children(
                arrival
                    .lines
                    .into_iter()
                    .map(|line| caption(palette.secondary, line)),
            )
            .into_any_element(),
    )
}

/// Where the session of a record is, when a button of the record does not take the person there:
/// `machine` is in the window's list of machines, by the name `listed`, or it is not.
fn opens_there(machine: &str, listed: Option<&str>) -> String {
    match listed {
        Some(listed) => {
            format!("The session is on {machine}. Open {listed} from the list of machines.")
        }
        None => format!("{machine} is not one of the machines of this window."),
    }
}

/// What the sentences of a move call the computer it arrives on: the machine in view, whose pane
/// this is, and not always the computer the window runs on (contract 22).
pub(in crate::views) fn arrived_on(wb: &Workbench) -> String {
    if wb.machines.in_view_is_local() {
        wb.computers.source_name().to_owned()
    } else {
        wb.machines.in_view_name()
    }
}

#[cfg(test)]
mod tests {
    use super::{arrived_on, opens_there};
    use crate::workbench::machines::testing;
    use gpui::TestAppContext;
    use soyeht_client::machines::THIS_COMPUTER;
    use soyeht_protocol::client_policy::MOVE_THIS_COMPUTER;

    #[test]
    fn a_dimmed_button_of_a_record_says_where_the_session_is_opened_from() {
        // The computer the window runs on goes by its host name on a record, not in the list.
        assert_eq!(
            opens_there("box", Some(THIS_COMPUTER)),
            "The session is on box. Open This computer from the list of machines."
        );
        assert!(opens_there("box", None).contains("not one of the machines"));
    }

    #[gpui::test]
    fn an_arrival_on_another_machine_names_that_machine_and_not_this_computer(
        cx: &mut TestAppContext,
    ) {
        for (remote, name) in [(true, "box"), (false, MOVE_THIS_COMPUTER)] {
            let workbench = testing::window(cx, remote);
            assert_eq!(workbench.read_with(cx, |wb, _| arrived_on(wb)), name);
        }
    }
}
