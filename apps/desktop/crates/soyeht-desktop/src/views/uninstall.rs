//! "Uninstall Soyeht…" (ADR 0118): the block of the Setup page and the sheet that asks what to do
//! with the data. The words are the shared client policy's, which the Mac's sheet says too; what
//! the buttons do is `uninstall_ui`. Removing the data is not the primary answer.

use super::{cards::Role, preferences::hairline_button, prelude::*, sheet, ui::section};
use crate::{
    theme::{Palette, pane_interior, type_scale},
    uninstall_ui,
};
use soyeht_client::uninstall::Uninstall;
use soyeht_protocol::client_policy::{
    CANCEL, UNINSTALL_DELETE, UNINSTALL_DELETE_SUMMARY, UNINSTALL_KEEP, UNINSTALL_KEEP_SUMMARY,
    UNINSTALL_MENU, UNINSTALL_SECTION_SUMMARY, UNINSTALL_SUMMARY, UNINSTALL_TITLE,
};

/// The heading of the Setup page's block.
const HEADING: &str = "Uninstall";

/// The block of the Setup page, when this copy of the app can be removed from here.
pub(super) fn block(
    state: &Uninstall,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
) -> Option<Div> {
    state.available().then(|| {
        let open = hairline_button(palette, "uninstall-open".into(), None, UNINSTALL_MENU)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| uninstall_ui::ask(this, cx)));
        section(palette, HEADING, UNINSTALL_SECTION_SUMMARY).child(row().child(open))
    })
}

/// The sheet while the question is open, drawn over the whole window.
pub(super) fn question(
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    state: &Uninstall,
    window: (f32, f32),
) -> Option<AnyElement> {
    let extent = super::trust_prompt::sheet_extent(window);
    if !state.shown() {
        return None;
    }
    let working = state.working();
    let sentence = |text: &'static str, color: u32| {
        ui_text(FontWeight::NORMAL, type_scale::CONTROL)
            .text_color(rgb(color))
            .child(text)
    };
    let answer = |key: &'static str, label: &'static str, role, delete_data: bool| {
        sheet::role_button(palette, key.into(), role)
            .when(working, |button| {
                button.opacity(pane_interior::DISABLED_OPACITY)
            })
            .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                uninstall_ui::answer(this, delete_data, cx)
            }))
    };
    let delete = answer(
        "uninstall-delete",
        UNINSTALL_DELETE,
        Role::Destructive,
        true,
    );
    let keep = answer("uninstall-keep", UNINSTALL_KEEP, Role::Primary, false);
    let back = sheet::role_button(palette, "uninstall-cancel".into(), Role::Secondary)
        .child(CANCEL)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| uninstall_ui::cancel(this, cx)));
    let close = close_button("uninstall-close", palette)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| uninstall_ui::cancel(this, cx)));
    let message = state.message().map(|(text, problem)| {
        sentence(
            text,
            if problem {
                palette.warning()
            } else {
                palette.secondary
            },
        )
    });
    let card = sheet::panel(palette, "uninstall", extent)
        .child(sheet::header(
            palette,
            UNINSTALL_TITLE,
            UNINSTALL_SUMMARY,
            close,
        ))
        .child(sentence(UNINSTALL_KEEP_SUMMARY, palette.secondary))
        .child(sentence(UNINSTALL_DELETE_SUMMARY, palette.secondary))
        .children(
            state
                .afterwards()
                .map(|note| sentence(note, palette.secondary)),
        )
        .children(message)
        .child(sheet::footer().child(back).child(delete).child(keep));
    Some(
        sheet::centered_layer(palette)
            .id("uninstall-overlay")
            .occlude()
            .child(card)
            .into_any_element(),
    )
}
