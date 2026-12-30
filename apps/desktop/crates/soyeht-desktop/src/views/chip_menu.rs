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
use soyeht_client::{Command, Connection, safe_defaults::PermissionChip};
use soyeht_protocol::{Pane, PaneMode};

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

/// The frame of a chip of the header.
fn header_chip(chip: SharedString, tooltip: String, palette: &'static Palette) -> Stateful<Div> {
    row()
        .id(chip)
        .tooltip(hint(tooltip, palette))
        .min_w_0()
        .max_w(px(pane_layout::HEADER_MODE_CHIP_WIDTH))
        .h(px(pane_layout::HEADER_HEIGHT))
        .overflow_hidden()
        .gap(px(space::X4))
        .px(px(space::X6))
        .rounded(px(radius::COMPACT))
}

/// The words of a chip of the header, cut at its end.
fn header_chip_label(text: String, tone: u32) -> Div {
    chrome_text(FontWeight::SEMIBOLD, type_scale::SMALL)
        .min_w_0()
        .truncate()
        .text_color(rgb(tone))
        .child(SharedString::from(text))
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
    let enabled = wb.config_enabled(pane);
    let open = wb.popup_open(&menu, enabled, cx);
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
    let frame = header_chip(id("pane-mode", &pane.pane_id), chip.help.clone(), palette);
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
            header_chip_label(chip.title.clone(), tone).when(chip.applying, |text| {
                text.opacity(pane_interior::DISABLED_OPACITY)
            }),
        );
    row()
        .relative()
        .min_w_0()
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

/// The label and tooltip of the header chip shown while another device holds a terminal pane's
/// size, or `None` when the chip is not shown.
pub(super) fn size_chip_text(pane: &Pane) -> Option<(String, String)> {
    if pane.mode != PaneMode::Terminal {
        return None;
    }
    let sized = pane.sized_by.as_ref()?;
    let device = sized
        .name
        .split(|ch: char| ch.is_control() || ch.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let device = if device.is_empty() { "Device" } else { &device };
    Some((
        format!("Sized by {device}"),
        format!("{device} shows this terminal at its own size. Click to take the size back."),
    ))
}

/// The chip in a terminal pane's header while a paired device holds its size; clicking sends
/// `pane.size.release`.
pub(super) fn header_size_chip(
    palette: &'static Palette,
    pane: &Pane,
    wb: &Workbench,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let (label, tooltip) = size_chip_text(pane)?;
    let enabled = wb.state.connection == Connection::Connected;
    let pane_id = pane.pane_id.clone();
    let frame = header_chip(id("pane-sized-by", &pane_id), tooltip, palette)
        .debug_selector(|| "pane-sized-by".to_owned())
        .min_w_0()
        .bg(rgb(palette.well))
        .when(enabled, |chip| {
            chip.cursor_pointer()
                .hover(|style| style.bg(rgb(palette.hover)))
        });
    let button = pressable(frame, enabled, cx, move |this, _| {
        let pane_id = pane_id.clone();
        this.send(Command::ReleaseSize { pane_id });
    });
    Some(
        button
            .child(header_chip_label(label, palette.secondary))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests;
