//! The sheet that adds a machine (contract 22, section 4.2): the address SSH reaches it by and an
//! optional name. The rules for the address are `soyeht_client::machines::Target`; the sheet only
//! asks, and says why a text was not taken.

use super::{
    form_fields,
    prelude::*,
    sheet,
    trust_prompt::sheet_extent,
    ui::{caption, close_button},
};
use crate::{
    theme::{Palette, pane_interior},
    workbench::machines::form,
};

const TITLE: &str = "Add a machine";
const SUBTITLE: &str =
    "A computer you reach with SSH. Soyeht runs there, and this window shows it beside this one.";

/// The sheet over the whole window while a machine is being added.
pub(super) fn machine_sheet(
    wb: &Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let adding = wb.machines.adding()?;
    let extent = sheet_extent((wb.window.width, wb.window.height));
    let close = close_button("machine-add-close", palette)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| form::cancel(this, cx)));
    let cancel = sheet::button(palette, "machine-add-cancel".into(), false)
        .cursor_pointer()
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| form::cancel(this, cx)))
        .child("Cancel");
    let add = sheet::button(palette, "machine-add-submit".into(), true)
        .cursor_pointer()
        .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| form::submit(this, cx)))
        .child("Add");
    let card = sheet::panel(palette, "machine-add", extent)
        .child(sheet::header(palette, TITLE, SUBTITLE, close))
        .child(
            column()
                .gap(px(crate::theme::space::X8))
                .child(form_fields::label(palette, "Address"))
                .child(form_fields::single_line(palette, &adding.target))
                .child(caption(palette).child("user@host, with :port when the port is not 22")),
        )
        .child(
            column()
                .gap(px(crate::theme::space::X8))
                .child(form_fields::label(palette, "Name (optional)"))
                .child(form_fields::single_line(palette, &adding.name)),
        )
        .children(adding.error.map(|error| {
            caption(palette)
                .text_color(rgb(palette.danger()))
                .child(error)
        }))
        .child(
            row()
                .justify_end()
                .gap(px(crate::theme::space::X8))
                .child(cancel)
                .child(add),
        );
    Some(
        sheet::centered_layer()
            .id("machine-add-overlay")
            .occlude()
            .child(card)
            .into_any_element(),
    )
}
