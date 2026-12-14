//! What a pane's header and card show while a message between agents is on screen (ADR 0184, the
//! Mac's `AgentMessageFlowViews`): a chip, `→ <recipient>` on the sender and `← <sender>` on the
//! recipient, and a rim of `accent` round the recipient's card. Nothing here takes the focus or
//! the pointer, and nothing animates, so there is no motion for Reduce Motion to remove.

use super::ui::row;
use crate::theme::{Palette, desktop, pane_shell, space, type_scale};
use gpui::{Div, FontWeight, ParentElement, SharedString, Styled, div, px, rgb};
use soyeht_client::message_flow::{Direction, Flow};

/// The chip of `flow`: the recipient's is the `accent` pill, so the eye lands there, and the
/// sender's a quiet `well` pill with an `accent` word.
pub(super) fn message_chip(flow: Option<&Flow>, palette: &Palette) -> Option<Div> {
    let flow = flow?;
    let (fill, ink) = match flow.end.direction {
        Direction::Received => (palette.accent, palette.on_accent),
        Direction::Sent => (palette.well, palette.accent),
    };
    Some(
        row()
            .min_w_0()
            .max_w(px(desktop::PANE_TITLE_MAX_WIDTH))
            .px(px(space::X6))
            .py(px(space::X1))
            .rounded_full()
            .bg(rgb(fill))
            .text_color(rgb(ink))
            .text_size(px(type_scale::SMALL))
            .font_weight(FontWeight::SEMIBOLD)
            .truncate()
            .child(SharedString::from(flow.end.text())),
    )
}

/// The rim over the card of the pane that received a message. It lies over the card without a hit.
pub(super) fn message_rim(palette: &Palette) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(px(pane_shell::CORNER_RADIUS))
        .border(px(pane_shell::FLOW_RIM_WIDTH))
        .border_color(rgb(palette.accent))
}
