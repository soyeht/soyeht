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
use soyeht_client::{
    Connection,
    r#move::{Action, menu::Entry, offers},
};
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
    let text = soyeht_client::r#move::chip_text(&wb.state, open, &pane.pane_id)?;
    let reopens = open.is_some_and(|held| held.is_of(&pane.pane_id));
    let chip = row()
        .id(id("move-chip", &pane.pane_id))
        .min_w_0()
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
    let reaches = wb.computers.holds_other_end(&open).is_some();
    let answers = wb.state.connection == Connection::Connected;
    let offered = offers(&open.side, &open.state, reaches, answers).iter();
    let buttons = offered.map(|action| {
        let (move_id, action) = (open.move_id.clone(), *action);
        let (key, text) = match action {
            Action::Finish => ("move-unfinished-finish", MOVE_FINISH),
            _ => ("move-unfinished-cancel", MOVE_CANCEL_MOVE),
        };
        hairline_button(palette, key.into(), None, text)
            .tab_stop(!wb.stage_covered())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                move_ui::decide_unfinished(this, &move_id, action, cx);
            }))
    });
    let buttons = row()
        .flex_none()
        .gap(px(crate::theme::space::X8))
        .children(buttons);
    Some(
        notice_row()
            .id("move-unfinished")
            .debug_selector(|| "move-unfinished".to_owned())
            .items_start()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(rgb(palette.ink))
                    .child(SharedString::from(open.text)),
            )
            .child(buttons)
            .into_any_element(),
    )
}
