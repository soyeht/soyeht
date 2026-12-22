//! A harness in a terminal. In the "+" menu, "Terminal" alone opens a plain shell; the folded row
//! under it lists the harnesses `soyeht_client::new_terminal` offers, and picking one opens a
//! terminal that runs it. A terminal pane's header says which harness the engine finds running
//! there.

use super::{
    menus,
    ui::{logo, row},
};
use crate::{
    assets,
    theme::{Palette, composer, desktop, menu, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    px, rgb,
};
use soyeht_client::new_terminal;
use soyeht_protocol::{HarnessInfo, Pane};

/// What the folded row says.
const TITLE: &str = "Terminal with an agent";

/// The folded row and, while `expanded`, one row for each harness of `harnesses` a terminal can
/// run; nothing while there is none.
pub(super) fn menu_rows(
    harnesses: &[HarnessInfo],
    expanded: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let offered = new_terminal::offered(harnesses);
    if offered.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![menus::on_pick(
        menus::disclosure(palette, "terminal-harnesses", TITLE, expanded),
        cx,
        |this, cx| this.toggle_terminal_harnesses(cx),
    )];
    if expanded {
        rows.extend(
            offered
                .into_iter()
                .map(|harness| harness_row(harness, palette, cx)),
        );
    }
    rows
}

/// One harness of the open list, its logo in the menu's icon column.
fn harness_row(
    harness: &HarnessInfo,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let id = harness.id.clone();
    let mark = assets::logo_path(&id)
        .map(|path| logo(path, menu::ICON_SIZE, palette.ink).into_any_element());
    let entry = menus::marked_item(
        palette,
        &format!("terminal-{id}"),
        mark,
        harness.name.clone(),
    );
    menus::on_pick(entry, cx, move |this, cx| {
        this.open_terminal_running(id.clone(), cx);
    })
}

/// The header's mark of the harness that runs in a terminal pane: its logo and name, cut short
/// where the pane is narrow. A plain shell has none.
pub(super) fn running_harness(pane: &Pane, palette: &Palette) -> Option<Div> {
    let harness = pane.terminal_harness.as_ref()?;
    Some(
        row()
            .min_w_0()
            .max_w(px(desktop::PANE_TITLE_MAX_WIDTH))
            .gap(px(space::X4))
            .text_size(px(type_scale::SMALL))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(palette.ink))
            .children(
                assets::logo_path(&harness.id)
                    .map(|path| logo(path, composer::HARNESS_LOGO_SIZE, palette.ink)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(harness.name.clone())),
            ),
    )
}
