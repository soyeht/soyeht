//! The pane's line about a switch of agent, above the composer: the other agent is starting, with
//! the working mark turning, or the switch failed, with the engine's reason until it is read.

use super::{Role, button, caption, card, turning};
use crate::{
    theme::{Palette, desktop, pane_interior, space},
    views::{prelude::*, ui::pressable},
};
use soyeht_client::switch::{Status, StatusKind};
use soyeht_protocol::client_policy;

pub(super) fn switch_card(
    pane_id: &str,
    status: Status,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let starting = status.kind == StatusKind::Starting;
    let color = if starting {
        palette.ink
    } else {
        palette.warning()
    };
    let mark = if starting {
        turning(id("switch-starting", pane_id), palette)
    } else {
        icon(Icon::Alert, desktop::INLINE_GLYPH, color).into_any_element()
    };
    let title = row()
        .gap(px(space::X6))
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_size(px(pane_interior::HEADING_POINT_SIZE))
        .text_color(rgb(color))
        .child(mark)
        .child(div().flex_1().min_w_0().child(status.title));
    let selector = if starting {
        "harness-switch-starting"
    } else {
        "harness-switch-failed"
    };
    let owner = pane_id.to_owned();
    card(pane_interior::COMPACT_SPACING, palette)
        .debug_selector(move || selector.to_owned())
        .child(title)
        .children(
            status
                .detail
                .map(|detail| caption(palette.secondary, detail)),
        )
        .children((!starting).then(|| {
            let ok = button(
                id("switch-failure-read", pane_id),
                Role::Secondary,
                client_policy::OK,
                palette,
            );
            row()
                .justify_end()
                .child(pressable(ok, true, cx, move |this, cx| {
                    this.state.dismiss_switch_failure(&owner);
                    cx.notify();
                }))
        }))
        .into_any_element()
}
