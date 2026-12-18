//! The two small things of a move on the window outside the sheet (contract 26, sections 10.2
//! and 10.5): the chip with the phase on the header of the pane that moves, and the banner
//! "A move to {machine} didn't finish." under the top bar.

use super::{hint::hint, menus, preferences::hairline_button, prelude::*, ui::notice_row};
use crate::theme::{Palette, desktop, type_scale};
use soyeht_client::r#move::{Action, menu::Entry};
use soyeht_protocol::{
    MoveSide, Pane,
    client_policy::{MOVE_CANCEL_MOVE, MOVE_FINISH, MOVE_MENU},
};

impl Workbench {
    /// The row "Move to..." of the pane's "..." menu: dimmed, with its reason under the pointer,
    /// when the session cannot move.
    pub(super) fn move_row(
        &self,
        pane: &Pane,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("more-move-{}", pane.pane_id);
        let entry = self.move_entry(pane);
        let item = menus::command(palette, &key, MOVE_MENU, "", entry == Entry::Enabled);
        match entry {
            Entry::Enabled => {
                let pane_id = pane.pane_id.clone();
                menus::on_pick(item, cx, move |this, cx| {
                    this.close_menu(cx);
                    this.open_move_sheet(&pane_id, cx);
                })
            }
            Entry::Disabled(Some(reason)) => item.tooltip(hint(reason, palette)).into_any_element(),
            Entry::Disabled(None) => item.into_any_element(),
        }
    }

    /// The phase of the move of this pane, in the header: "Packing the work", "Sending 12 of 40
    /// MB". Pressing it brings the sheet back when this window runs the move.
    pub(super) fn move_chip(
        &self,
        pane: &Pane,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let text = self.state.move_chip(&pane.pane_id)?;
        let reopens = self
            .moving
            .as_ref()
            .is_some_and(|ui| ui.sheet.pane_id == pane.pane_id);
        let chip = row()
            .id(id("move-chip", &pane.pane_id))
            .flex_none()
            .max_w(px(desktop::CHIP_MAX_WIDTH))
            .gap(px(crate::theme::space::X4))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(type_scale::SMALL))
            .text_color(rgb(palette.accent))
            .child(icon(Icon::Refresh, desktop::INLINE_GLYPH, palette.accent))
            .child(div().min_w_0().truncate().child(SharedString::from(text)))
            .when(reopens, |chip| {
                chip.cursor_pointer().own_press().on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.show_move_sheet(true, cx)),
                )
            });
        Some(chip.into_any_element())
    }

    /// "A move to {machine} didn't finish." with Finish and Cancel the move, for the first move
    /// that waits for the person. A move this window runs is not one of them.
    pub(super) fn unfinished_banner(
        &self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self
            .state
            .unfinished_moves(&self.driven_moves())
            .into_iter()
            .next()?;
        // The carrier of this window starts from this computer's end of a move; the other end's
        // banner only says which computer to open, and where the other end is not in the window
        // there is nothing to press.
        let reachable = open.side == MoveSide::Source
            && open.peer.as_ref().is_some_and(|peer| {
                self.computers
                    .targets()
                    .iter()
                    .any(|other| other.peer.engine_id == peer.engine_id)
            });
        let buttons = reachable.then(|| {
            let (finish, cancel) = (open.move_id.clone(), open.move_id.clone());
            row()
                .flex_none()
                .gap(px(crate::theme::space::X8))
                .child(
                    hairline_button(palette, "move-unfinished-finish".into(), None, MOVE_FINISH)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.decide_unfinished(&finish, Action::Finish, cx);
                        })),
                )
                .child(
                    hairline_button(
                        palette,
                        "move-unfinished-cancel".into(),
                        None,
                        MOVE_CANCEL_MOVE,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.decide_unfinished(&cancel, Action::CancelMove, cx);
                        },
                    )),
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
}
