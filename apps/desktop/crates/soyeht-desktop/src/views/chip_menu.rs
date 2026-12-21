//! The chips that open a menu: what presses them (`toggles_menu`, the composer's and the header's)
//! and the permission mode chip of an agent pane's header.

use super::{
    prelude::*,
    ui::{hint, pressable},
};
use crate::{
    open_menu::Menu,
    theme::{Palette, desktop, pane_interior, pane_layout, radius, space, type_scale},
};
use gpui::{Anchor, Stateful};
use soyeht_client::safe_defaults::PermissionChip;
use soyeht_protocol::Pane;

/// A chip that opens, or closes, `menu` when it is pressed while `enabled`: a pointer and a hover
/// while it can be, dimmed while it cannot. The composer's chips and the header's mode chip use it.
pub(super) fn toggles_menu(
    chip: Stateful<Div>,
    enabled: bool,
    palette: &Palette,
    menu: Menu,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    pressable(
        chip.when(enabled, |chip| {
            chip.cursor_pointer()
                .hover(|style| style.bg(rgb(palette.hover)))
        }),
        enabled,
        cx,
        move |this, cx| this.toggle_menu(menu.clone(), cx),
    )
}

/// The permission mode of an agent pane, in the header: the harness's own name for it, in the
/// warning role while it approves every action without asking. A click opens the same menu of
/// modes as the composer's chip, under the chip (contract 25).
pub(super) fn header_mode_chip(
    wb: &mut Workbench,
    pane: &Pane,
    chip: &PermissionChip,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let menu = Menu::PaneMode {
        pane_id: pane.pane_id.clone(),
        config_id: chip.config_id.clone(),
    };
    let open = wb.menus.is_open(&menu);
    let choices: Vec<(String, String, bool)> = chip
        .modes
        .iter()
        .map(|mode| (mode.value.clone(), mode.name.clone(), mode.full_access))
        .collect();
    let rows = open.then(|| {
        super::composer::config_rows(
            &pane.pane_id,
            &chip.config_id,
            &choices,
            chip.current.as_deref(),
            palette,
            cx,
        )
    });
    let tone = if chip.full_access {
        palette.warning()
    } else {
        palette.secondary
    };
    let enabled = wb.config_enabled(pane);
    let frame = row()
        .id(id("pane-mode", &pane.pane_id))
        .tooltip(hint(chip.help.clone(), palette))
        .flex_none()
        .max_w(px(pane_layout::HEADER_MODE_CHIP_WIDTH))
        .h(px(pane_layout::HEADER_HEIGHT))
        .gap(px(space::X4))
        .px(px(space::X6))
        .rounded(px(radius::COMPACT));
    let button = toggles_menu(frame, enabled, palette, menu, cx)
        .child(icon(
            if chip.full_access {
                Icon::ShieldAlert
            } else {
                Icon::Shield
            },
            desktop::HEADER_ACTION_GLYPH,
            tone,
        ))
        .child(
            chrome_text(FontWeight::SEMIBOLD, type_scale::SMALL)
                .min_w_0()
                .truncate()
                .text_color(rgb(tone))
                .when(chip.applying, |text| {
                    text.opacity(pane_interior::DISABLED_OPACITY)
                })
                .child(SharedString::from(chip.title.clone())),
        );
    div()
        .relative()
        .flex_none()
        .child(button)
        .children(rows.map(|rows| {
            super::menus::popup(
                palette,
                Anchor::TopLeft,
                (0.0, pane_layout::HEADER_HEIGHT + space::X4),
                super::menus::list(rows),
                cx,
            )
        }))
        .into_any_element()
}
