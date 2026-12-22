//! A harness in a terminal. In the "+" menu, "Terminal" alone opens a plain shell; the folded row
//! under it lists the harnesses `soyeht_client::new_terminal` offers, and picking one opens a
//! terminal that runs it. A terminal pane's header says which harness the engine finds running
//! there.

use super::{
    menus,
    ui::{column, logo, row},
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
use soyeht_client::new_terminal::{self, Choice};
use soyeht_protocol::{Pane, PaneMode};

/// What the folded row says.
const TITLE: &str = "Terminal with an agent";

/// The folded row and, while the list is open, one row for each harness a terminal can run;
/// nothing while there is none.
pub(super) fn menu_rows(
    workbench: &Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let listed = workbench.menus.terminal_harnesses();
    let choices = new_terminal::choices(workbench.state.harnesses(), listed.unwrap_or_default());
    if choices.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![menus::on_pick(
        menus::disclosure(palette, "terminal-harnesses", TITLE, listed.is_some()),
        cx,
        |this, cx| this.toggle_terminal_harnesses(cx),
    )];
    if listed.is_some() {
        rows.extend(
            choices
                .into_iter()
                .map(|choice| harness_row(choice, palette, cx)),
        );
    }
    rows
}

/// One harness of the open list, its logo in the menu's icon column. One that can no longer be
/// started takes no press, and says why under its name.
fn harness_row(
    choice: Choice,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let Choice { id, title, blocker } = choice;
    let mark = assets::logo_path(&id)
        .map(|path| logo(path, menu::ICON_SIZE, palette.ink).into_any_element());
    let entry = menus::marked_item(
        palette,
        &format!("terminal-{id}"),
        mark,
        (title, blocker.is_none()),
    );
    if let Some(blocker) = blocker {
        return column()
            .child(entry)
            .child(menus::note(palette, blocker.explanation()))
            .into_any_element();
    }
    menus::on_pick(entry, cx, move |this, cx| {
        this.open_terminal_running(id.clone(), cx);
    })
}

/// The header's mark of the harness that runs in a terminal pane: its logo and name, cut short
/// where the pane is narrow. A plain shell has none.
pub(super) fn running_harness(pane: &Pane, palette: &Palette) -> Option<Div> {
    let harness = pane
        .terminal_harness
        .as_ref()
        .filter(|_| pane.mode == PaneMode::Terminal)?;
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
