//! The two small things of a move on the window outside the sheet (contract 26, sections 10.2
//! and 10.5): the chip with the phase on the header of the pane that moves, and the banner
//! "A move to {machine} didn't finish." under the top bar.

use super::{
    cards::arrived_on, hint::hint, menus, preferences::hairline_button, prelude::*, ui::notice_row,
};
use crate::{
    move_ui::{self, Act},
    theme::{Palette, desktop, type_scale},
};
use soyeht_client::r#move::{Action, menu::Entry};
use soyeht_protocol::{
    Pane,
    client_policy::{MOVE_CANCEL_MOVE, MOVE_FINISH, MOVE_MENU},
};

/// The row "Move to..." of the pane's "..." menu: dimmed, with its reason under the pointer,
/// when the session cannot move.
pub(super) fn move_row(
    wb: &Workbench,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
    pane: &Pane,
) -> AnyElement {
    let key = format!("more-move-{}", pane.pane_id);
    let entry = move_ui::entry(wb, pane);
    let item = menus::command(palette, &key, MOVE_MENU, "", entry == Entry::Enabled);
    match entry {
        Entry::Enabled => {
            let pane_id = pane.pane_id.clone();
            menus::on_pick(item, cx, move |this, cx| {
                this.close_menu(cx);
                move_ui::open(this, &pane_id, cx);
            })
        }
        Entry::Disabled(Some(reason)) => item.tooltip(hint(reason, palette)).into_any_element(),
        Entry::Disabled(None) => item.into_any_element(),
    }
}

/// The phase of the move of this pane, in the header: "Packing the work", "Sending 12 of 40
/// MB". Pressing it brings the sheet back when this window runs the move.
pub(super) fn move_chip(
    pane: &Pane,
    cx: &mut Context<Workbench>,
    wb: &Workbench,
    palette: &'static Palette,
) -> Option<AnyElement> {
    let open = wb.moving.as_ref();
    let told = wb.state.move_chip(&pane.pane_id);
    let text = told.or_else(|| open?.chip(&pane.pane_id))?;
    let reopens = open.is_some_and(|held| held.is_of(&pane.pane_id));
    let chip = row()
        .id(id("move-chip", &pane.pane_id))
        .flex_none()
        .max_w(px(desktop::CHIP_MAX_WIDTH))
        // The header's own gap on each side again: the chip is a word of the header, not part of
        // the status that follows it.
        .mx(px(crate::theme::space::X7))
        .gap(px(crate::theme::space::X4))
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(type_scale::SMALL))
        .text_color(rgb(palette.accent))
        .child(icon(Icon::Refresh, desktop::INLINE_GLYPH, palette.accent))
        .child(div().min_w_0().truncate().child(SharedString::from(text)))
        .when(reopens, |chip| {
            chip.cursor_pointer().own_press().on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    move_ui::act(this, Act::Reopen, cx);
                },
            ))
        });
    Some(chip.into_any_element())
}

/// "A move to {machine} didn't finish." with Finish and Cancel the move, for the first move
/// that waits for the person. A move this window runs is not one of them.
pub(super) fn unfinished_banner(
    palette: &'static Palette,
    wb: &Workbench,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let open = wb
        .state
        .unfinished_moves(&move_ui::driven(wb), &arrived_on(wb))
        .into_iter()
        .next()?;
    // The carrier starts from the source's end of a move, which is the machine in view; the other
    // end's banner only says that it did not finish, and where the other end is not in the window
    // there is nothing to press (the one rule that opens the sheet too).
    let reachable = wb.computers.holds_other_end(&open).is_some();
    let buttons = reachable.then(|| {
        let (finish, cancel) = (open.move_id.clone(), open.move_id.clone());
        row()
            .flex_none()
            .gap(px(crate::theme::space::X8))
            .child(
                hairline_button(palette, "move-unfinished-finish".into(), None, MOVE_FINISH)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        move_ui::decide_unfinished(this, &finish, Action::Finish, cx);
                    })),
            )
            .child(
                hairline_button(
                    palette,
                    "move-unfinished-cancel".into(),
                    None,
                    MOVE_CANCEL_MOVE,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    move_ui::decide_unfinished(this, &cancel, Action::CancelMove, cx);
                })),
            )
    });
    Some(
        notice_row()
            .id("move-unfinished")
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(rgb(palette.ink))
                    .child(SharedString::from(open.text)),
            )
            .children(buttons)
            .into_any_element(),
    )
}
