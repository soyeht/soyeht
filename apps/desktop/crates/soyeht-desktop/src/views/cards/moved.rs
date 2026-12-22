//! What a pane says of a move that happened (contract 26, section 10.2): the record the source
//! pane became, with "Open there" and "Bring it back", and the arrival on the target, with how the
//! conversation continued and what the target warned of. Flat cards of the approved interior.

use super::{Role, button, caption, card, heading};
use crate::{
    theme::{Palette, pane_interior},
    views::{hint::hint, prelude::*, ui::not_available},
};
use soyeht_protocol::{
    Pane,
    client_policy::{MOVE_BRING_BACK, MOVE_OPEN_THERE},
};

/// The record of a pane whose session moved, and the arrival of one that came from another
/// computer; none for any other pane.
pub(super) fn move_cards(
    wb: &Workbench,
    pane: &Pane,
    palette: &'static Palette,
) -> Option<AnyElement> {
    if let Some(record) = wb.state.move_record(&pane.pane_id) {
        // Another computer's panes are not in this window yet (contract 22, slice F4).
        let machine = record.peer.name.clone();
        let there = |key: &str, text: &'static str| {
            button(id(key, &pane.pane_id), Role::Secondary, text, palette)
                .opacity(pane_interior::DISABLED_OPACITY)
                .tooltip(hint(not_available(&machine), palette))
        };
        return Some(
            card(pane_interior::COMPACT_SPACING, palette)
                .child(heading(Icon::ArrowRightCircle, palette.ink, record.text))
                .child(
                    row()
                        .gap(px(pane_interior::COMPACT_SPACING))
                        .justify_end()
                        .child(there("move-bring-back", MOVE_BRING_BACK))
                        .child(there("move-open-there", MOVE_OPEN_THERE)),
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

/// What the sentences of a move call the computer it arrives on: the machine in view, whose pane
/// this is, and not always the computer the window runs on (contract 22).
pub(in crate::views) fn arrived_on(wb: &Workbench) -> String {
    if wb.machines.in_view_is_local() {
        wb.computers.this_name().to_owned()
    } else {
        wb.machines.in_view_name()
    }
}

#[cfg(test)]
mod tests {
    use super::arrived_on;
    use crate::workbench::machines::testing;
    use gpui::TestAppContext;

    #[gpui::test]
    fn an_arrival_on_another_machine_names_that_machine_and_not_this_computer(
        cx: &mut TestAppContext,
    ) {
        for (remote, name) in [(true, "box"), (false, "this computer")] {
            let workbench = testing::window(cx, remote);
            assert_eq!(workbench.read_with(cx, |wb, _| arrived_on(wb)), name);
        }
    }
}
