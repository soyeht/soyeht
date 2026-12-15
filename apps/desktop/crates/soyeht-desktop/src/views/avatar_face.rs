//! The face section of the avatar screen (ADR 0166, contract 19 sections 9 to 11): what is going on
//! or what stops the face from being made, the one button for what to do next, how far the job has
//! gone, and the image service with its key and, under "Advanced", its address and model. What it
//! says is `soyeht_client::avatar_settings::FaceState`, which the Mac's and the phone's screen pass
//! the same cases for; the window draws it flat, with palette roles only.

use super::avatar_settings::{Drawing, action_button, caption_in, group, small};
use super::{
    form_fields::single_line,
    option_row::{Detail, detail_rows},
    prelude::*,
    ui::disclosure_chevron,
};
use crate::avatar_settings_ui::{self as ui_state, Choice};
use crate::theme::{Palette, pane_interior, space, type_scale};
use gpui::relative;
use soyeht_client::avatar_settings::{
    ADDRESS, ADVANCED, IMAGE_SERVICE, KEY_ASKED, KEY_STORED, MODEL, REMOVE_KEY_BUTTON,
    SAVE_KEY_BUTTON,
};

pub(super) fn face_section(wb: &Workbench, drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (palette, sheet) = (drawing.palette, drawing.sheet);
    let mut section = group(palette, "Face");
    let Some(face) = wb.state.avatar_face_state() else {
        return section;
    };
    section = section.child(caption_in(&face.caption, palette.ink));
    if let Some((done, total)) = face.progress.filter(|(_, total)| *total > 0) {
        section = section.child(progress_bar(palette, done, total));
    }
    if let Some(failure) = &sheet.face.failure {
        section = section.child(caption_in(failure, palette.danger()));
    }
    if let Some(title) = face.button {
        section = section.child(row().child(action_button(
            palette,
            "avatar-face-action",
            (title, true, face.enabled),
            cx,
            ui_state::face_perform,
        )));
    }
    if wb.state.avatar_face_providers().is_empty() {
        return section;
    }
    provider_rows(section, wb, drawing, cx)
}

/// How far a job has gone: the accent on the well, as wide as `done` of `total`.
fn progress_bar(palette: &Palette, done: u32, total: u32) -> Div {
    let share = (done as f32 / total as f32).clamp(0.0, 1.0);
    div()
        .h(px(space::X6))
        .w_full()
        .rounded(px(pane_interior::WELL_RADIUS))
        .bg(rgb(palette.well))
        .overflow_hidden()
        .child(div().h_full().w(relative(share)).bg(rgb(palette.accent)))
}

/// The image service, what it receives, its key, and "Advanced".
fn provider_rows(
    mut section: Div,
    wb: &Workbench,
    drawing: &Drawing,
    cx: &mut Context<Workbench>,
) -> Div {
    let (palette, sheet, ui) = (drawing.palette, drawing.sheet, drawing.ui);
    let chosen = wb
        .state
        .avatar_face_provider()
        .map(|provider| provider.id.clone())
        .unwrap_or_default();
    let detail = Detail {
        key: "avatar-face-provider",
        title: (Icon::Cpu, IMAGE_SERVICE),
        choice: Choice::Provider,
        chosen: &chosen,
        first: None,
        entries: wb
            .state
            .avatar_face_providers()
            .iter()
            .map(|provider| (provider.id.clone(), provider.name.clone()))
            .collect(),
        set: |sheet, id| sheet.face.choose(id),
    };
    section = detail_rows(section, drawing, detail, cx);
    let Some(provider) = wb.state.avatar_face_provider() else {
        return section;
    };
    section = section.child(small(palette, &provider.summary));
    if let Some(disclosure) = wb.state.avatar_face_disclosure() {
        section = section.child(caption_in(&disclosure, palette.secondary));
    }
    if provider.needs_key {
        // The field is read as the sheet is drawn, as the name's is, so the button follows typing.
        let key_empty = ui.key.read(&*cx).draft().text().trim().is_empty();
        let stored = wb.state.avatar_face_has_key();
        let mut buttons = row().gap(px(space::X10)).child(action_button(
            palette,
            "avatar-face-key-save",
            (SAVE_KEY_BUTTON, false, !sheet.face.busy && !key_empty),
            cx,
            ui_state::face_save_key,
        ));
        if stored {
            buttons = buttons.child(action_button(
                palette,
                "avatar-face-key-clear",
                (REMOVE_KEY_BUTTON, false, !sheet.face.busy),
                cx,
                ui_state::face_clear_key,
            ));
        }
        section = section
            .child(small(palette, if stored { KEY_STORED } else { KEY_ASKED }))
            .child(single_line(palette, &ui.key, cx))
            .child(buttons);
    }
    section = section.child(advanced_toggle(palette, sheet.face.advanced, cx));
    if sheet.face.advanced {
        section =
            section
                .child(small(palette, ADDRESS))
                .child(single_line(palette, &ui.endpoint, cx));
        if provider.takes_model {
            section = section
                .child(small(palette, MODEL))
                .child(single_line(palette, &ui.model, cx));
        }
    }
    section
}

/// "Advanced", which opens the address and the model of the service.
fn advanced_toggle(
    palette: &'static Palette,
    open: bool,
    cx: &mut Context<Workbench>,
) -> gpui::Stateful<Div> {
    row()
        .id("avatar-face-advanced")
        .cursor_pointer()
        .gap(px(space::X4))
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.secondary))
        .child(disclosure_chevron(open, palette.secondary))
        .child(ADVANCED)
        .own_press()
        .on_click(
            cx.listener(|this, _: &ClickEvent, _, cx| ui_state::face_toggle_advanced(this, cx)),
        )
}
