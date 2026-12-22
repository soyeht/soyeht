//! What a pane says of a move that happened (contract 26, section 10.2): the record the source
//! pane became, with "Open there" and "Bring it back", and the arrival on the target, with how the
//! conversation continued and what the target warned of. Flat cards of the approved interior.

use super::{Role, button, caption, card, heading};
use crate::{
    move_ui,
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
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    if let Some(record) = wb.state.move_record(&pane.pane_id) {
        let machine = record.peer.name.clone();
        // "Bring it back" asks the computer the session went to, so it is live while the window
        // reaches that computer. The window does not go from a move to a pane of the machine it
        // went to yet, so "Open there" is not.
        let reaches = wb.computers.reaches(&record).is_some();
        let pane_id = pane.pane_id.clone();
        let bring_back = button(
            id("move-bring-back", &pane.pane_id),
            Role::Secondary,
            MOVE_BRING_BACK,
            palette,
        );
        let bring_back = if reaches {
            bring_back.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                move_ui::bring_back(this, &pane_id, cx);
            }))
        } else {
            bring_back
                .opacity(pane_interior::DISABLED_OPACITY)
                .tooltip(hint(not_available(&machine), palette))
        };
        let open_there = button(
            id("move-open-there", &pane.pane_id),
            Role::Secondary,
            MOVE_OPEN_THERE,
            palette,
        )
        .opacity(pane_interior::DISABLED_OPACITY)
        .tooltip(hint(not_available(&machine), palette));
        return Some(
            card(pane_interior::COMPACT_SPACING, palette)
                .child(heading(Icon::ArrowRightCircle, palette.ink, record.text))
                .child(
                    row()
                        .gap(px(pane_interior::COMPACT_SPACING))
                        .justify_end()
                        .child(bring_back)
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

/// What the sentences of an arrival call the computer it is on: the machine in view, whose pane
/// this is, and not always the computer the window runs on (contract 22).
fn arrived_on(wb: &Workbench) -> String {
    if !wb.machines.in_view_is_local() {
        return wb.machines.in_view_name();
    }
    wb.computers
        .this
        .as_ref()
        .map_or("this computer", |this| this.peer.name.as_str())
        .to_owned()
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
