//! The avatar screen of a workspace, as the Mac's sheet draws it (ADR 0166 section 3): the title,
//! the sections in the order of the design (picture, face, agent, hearing, voice, persona), and the bar
//! with Cancel and Save. What it says and decides is `soyeht_client::avatar_settings`; the hearing
//! and the voice are `avatar_voice_sections`; what the window keeps and what a click does is
//! `avatar_settings_ui`.

use super::{
    avatar_face::face_section,
    avatar_voice_sections as voice,
    form_fields::{editor, label, single_line},
    harness_menu::{Pick, Picker},
    menus,
    option_row::{Detail, choice_block, choice_row, detail_rows},
    prelude::*,
    sheet,
    ui::{caption, rule},
};
use crate::{
    avatar_settings_ui::{self as ui_state, AvatarSheetUi, Choice},
    theme::{Palette, desktop, layout, pane_interior, space, type_scale},
};
use gpui::{ImageFormat, ImageSource, ObjectFit, StyledImage, img};
use soyeht_client::avatar_settings::{Facts, Sheet, initial};
use soyeht_protocol::{Avatar, limits};
use std::{rc::Rc, sync::Arc};

const TITLE: &str = "Avatar";
const SUBTITLE: &str = "Who this workspace talks to.";
const PICTURE_KEPT: &str = "The picture is kept by your Soyeht engine. You are responsible for the likeness of whoever it shows.";

/// What the sheet is drawn from, read once per frame.
pub(super) struct Drawing<'a> {
    pub palette: &'static Palette,
    pub sheet: &'a Sheet,
    pub facts: Facts<'a>,
    pub ui: &'a AvatarSheetUi,
}

/// The sheet while an avatar screen is open, drawn over the whole window.
pub(super) fn sheet(
    wb: &mut Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    if !ui_state::shown(wb) {
        return None;
    }
    ui_state::sync_fields(wb, cx);
    let choices = ui_state::choices(wb);
    let (width, height) = super::trust_prompt::sheet_extent((wb.window.width, wb.window.height));
    let drawing = Drawing {
        palette,
        sheet: wb.state.avatar_settings()?,
        facts: wb.state.avatar_facts(&choices),
        ui: wb.avatar_ui.as_ref()?,
    };
    let saving = drawing.sheet.is_saving();
    let body = column()
        .gap(px(space::X24))
        .when(saving, |body| body.opacity(pane_interior::DISABLED_OPACITY))
        .child(picture_section(&drawing, cx))
        .child(face_section(wb, &drawing, cx))
        .child(agent_section(wb, &drawing, cx))
        .child(voice::hearing_section(&drawing, cx))
        .child(voice::voice_section(&drawing, cx))
        .child(persona_section(&drawing, cx));
    let close = close_button("avatar-settings-close", palette)
        .when(!saving, |button| {
            button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| ui_state::close(this, cx)))
        })
        .when(saving, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        });
    // The header and the bar stay; the sections between them scroll.
    let card = sheet::card(palette, "avatar-settings")
        .w(px(width))
        .max_h(px(height))
        .text_color(rgb(palette.ink))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(sheet::header(palette, TITLE, SUBTITLE, close))
        .child(rule(palette.well, desktop::HAIRLINE))
        .child(
            div()
                .id("avatar-settings-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&drawing.ui.scroll)
                .child(body),
        )
        .child(rule(palette.well, desktop::HAIRLINE))
        .child(bar(&drawing, cx));
    Some(
        sheet::centered_layer(palette)
            .id("avatar-settings-overlay")
            .occlude()
            .child(card)
            .into_any_element(),
    )
}

/// The avatars of the library with their faces, the way in for a new picture, and the name.
fn picture_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let d = drawing;
    let (palette, sheet, facts, ui) = (d.palette, d.sheet, &d.facts, d.ui);
    let selected = sheet.selected(facts);
    let mut tiles: Vec<AnyElement> = facts
        .avatars
        .iter()
        .map(|avatar| {
            let chosen = selected.is_some_and(|known| known.avatar_id == avatar.avatar_id);
            let picked = avatar.clone();
            let tile = tile(palette, avatar, ui, chosen);
            menus::on_pick(tile, cx, move |this, cx| {
                ui_state::choose(this, cx, |sheet, choices| sheet.select(&picked, choices));
            })
        })
        .collect();
    tiles.push(upload_tile(palette, ui.uploading, cx));
    let mut section =
        group(palette, "Picture").child(row().flex_wrap().gap(px(space::X10)).children(tiles));
    if ui.uploading || sheet.intake.picture.is_some() {
        section = section.child(upload_form(drawing, cx));
    }
    if selected.is_some() {
        section = section
            .child(small(palette, "Name"))
            .child(single_line(palette, &ui.name, cx));
    }
    section
}

/// "Thinks with", "Model" and "Effort": the agent the avatar's conversation runs on.
fn agent_section(wb: &Workbench, drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (palette, sheet, ui) = (drawing.palette, drawing.sheet, drawing.ui);
    let harness = sheet.draft.harness.as_str();
    let agent_name = wb.state.harness_name(harness).unwrap_or("Choose an agent");
    let row = choice_row(
        palette,
        "avatar-agent",
        (Icon::Cpu, "Thinks with"),
        agent_name.to_owned(),
        ui.choice == Some(Choice::Agent),
        Choice::Agent,
        cx,
    );
    let list = (ui.choice == Some(Choice::Agent)).then(|| {
        let pick: Pick = Rc::new(ui_state::choose_agent);
        let picker = Picker {
            chosen: Some(harness),
            ..Picker::default()
        };
        menus::list(wb.harness_rows(picker, palette, &pick, cx))
    });
    let mut section = group(palette, "Agent").child(choice_block(
        drawing,
        "avatar-agent",
        Choice::Agent,
        row,
        list,
    ));
    let Some(catalogue) = wb.state.catalogue(harness) else {
        return section;
    };
    let models = Detail {
        key: "avatar-model",
        title: (Icon::Cpu, "Model"),
        choice: Choice::Model,
        chosen: &sheet.draft.model,
        first: Some("Default"),
        entries: catalogue
            .models
            .iter()
            .map(|model| (model.id.clone(), model.name.clone()))
            .collect(),
        set: |sheet, id| id.clone_into(&mut sheet.draft.model),
    };
    let efforts = catalogue.effort_option().map(|effort| Detail {
        key: "avatar-effort",
        title: (Icon::Cpu, "Effort"),
        choice: Choice::Effort,
        chosen: &sheet.draft.effort,
        first: Some("Default"),
        entries: effort
            .options
            .iter()
            .map(|choice| (choice.value.clone(), choice.name.clone()))
            .collect(),
        set: |sheet, id| id.clone_into(&mut sheet.draft.effort),
    });
    for detail in [Some(models), efforts].into_iter().flatten() {
        section = detail_rows(section, drawing, detail, cx);
    }
    section
}

/// A heading and what goes under it, the rhythm of every section of the screen.
pub(super) fn group(palette: &Palette, title: &str) -> Div {
    column().gap(px(space::X8)).child(label(palette, title))
}

/// A line of small text in the secondary ink.
pub(super) fn small(palette: &Palette, text: &str) -> Div {
    caption(palette).child(SharedString::from(text.to_owned()))
}

/// A line of small text in the accent that does `act` when pressed.
pub(super) fn link(
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
    (key, text): (&'static str, &'static str),
    act: fn(&mut Workbench, &mut Context<Workbench>),
) -> gpui::Stateful<Div> {
    row()
        .id(key)
        .cursor_pointer()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.accent))
        .child(text)
        .own_press()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| act(this, cx)))
}

/// A line of small text in `color`.
pub(super) fn caption_in(text: &str, color: u32) -> Div {
    div()
        .min_w_0()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(color))
        .child(SharedString::from(text.to_owned()))
}

/// One avatar of the picker: its face, or its initial when this device has none.
fn tile(
    palette: &'static Palette,
    avatar: &Avatar,
    ui: &AvatarSheetUi,
    chosen: bool,
) -> gpui::Stateful<Div> {
    let side = layout::AVATAR_THUMBNAIL_SIZE;
    let face = match ui.face_of(&avatar.avatar_id) {
        Some(file) => img(file)
            .size(px(side))
            .rounded(px(pane_interior::CARD_RADIUS))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => centered(side)
            .text_size(px(type_scale::SUBHEADING))
            .text_color(rgb(palette.secondary))
            .child(initial(&avatar.name))
            .into_any_element(),
    };
    tile_frame(
        palette,
        format!("avatar-tile-{}", avatar.avatar_id),
        &avatar.name,
        face,
        chosen,
    )
}

/// A square with its content in the middle.
fn centered(side: f32) -> Div {
    div().size(px(side)).flex().items_center().justify_center()
}

/// The "Upload" tile that opens the form for a new picture.
fn upload_tile(palette: &'static Palette, open: bool, cx: &mut Context<Workbench>) -> AnyElement {
    let plus = centered(layout::AVATAR_THUMBNAIL_SIZE).child(icon(
        Icon::Plus,
        type_scale::SUBHEADING,
        palette.secondary,
    ));
    let tile = tile_frame(
        palette,
        "avatar-upload".to_owned(),
        "Upload",
        plus.into_any_element(),
        open,
    );
    menus::on_pick(tile, cx, |this, cx| {
        if this
            .state
            .avatar_settings()
            .is_some_and(|sheet| sheet.is_saving() || sheet.intake.working)
            || this
                .avatar_ui
                .as_ref()
                .is_some_and(AvatarSheetUi::reading_picture)
        {
            return;
        }
        if let Some(ui) = this.avatar_ui.as_mut() {
            ui.uploading = !ui.uploading;
        }
        cx.notify();
    })
}

/// A square on the well with the name under it; the chosen one has the accent around it.
fn tile_frame(
    palette: &'static Palette,
    key: String,
    title: &str,
    face: AnyElement,
    chosen: bool,
) -> gpui::Stateful<Div> {
    let side = layout::AVATAR_THUMBNAIL_SIZE;
    let edge = if chosen { palette.accent } else { palette.well };
    column()
        .id(SharedString::from(key))
        .gap(px(space::X4))
        .w(px(side))
        .cursor_pointer()
        .child(
            div()
                .size(px(side))
                .rounded(px(pane_interior::CARD_RADIUS))
                .overflow_hidden()
                .bg(rgb(palette.well))
                .border_2()
                .border_color(rgb(edge))
                .child(face),
        )
        .child(caption_in(title, palette.ink).truncate().w(px(side)))
}

/// A button of the sheet's footers that does nothing, dimmed, while `enabled` is false.
pub(super) fn action_button(
    palette: &'static Palette,
    key: &'static str,
    (text, primary, enabled): (&'static str, bool, bool),
    cx: &mut Context<Workbench>,
    act: fn(&mut Workbench, &mut Context<Workbench>),
) -> gpui::Stateful<Div> {
    sheet::button(palette, key.into(), primary)
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| act(this, cx)))
        })
        .when(!enabled, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .child(text)
}

/// "Upload a picture": choose a file, name it, add it.
fn upload_form(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let d = drawing;
    let (palette, sheet, facts, ui) = (d.palette, d.sheet, &d.facts, d.ui);
    let intake = &sheet.intake;
    let blocker = sheet.intake_blocker(facts.avatars.len());
    let chosen = intake.picture.is_some();
    let busy = intake.working || ui.reading_picture() || sheet.is_saving();
    let can_choose = !busy;
    let choose = action_button(
        palette,
        "avatar-upload-choose",
        (
            if chosen {
                "Choose another"
            } else {
                "Choose a picture"
            },
            !chosen,
            can_choose,
        ),
        cx,
        ui_state::pick_picture,
    );
    let face = intake.face.as_ref().map(|bytes| {
        let png = gpui::Image::from_bytes(ImageFormat::Png, bytes.clone());
        img(ImageSource::Image(Arc::new(png)))
            .size(px(layout::AVATAR_THUMBNAIL_SIZE))
            .rounded(px(pane_interior::CARD_RADIUS))
            .object_fit(ObjectFit::Cover)
    });
    let can_add = blocker.is_none() && !busy;
    let add = action_button(
        palette,
        "avatar-upload-add",
        ("Add to library", can_add, can_add),
        cx,
        ui_state::add_picture,
    );
    let why = chosen
        .then(|| blocker.map(|text| small(palette, &text)))
        .flatten();
    column()
        .gap(px(space::X8))
        .child(row().gap(px(space::X10)).children(face).child(choose))
        .child(small(palette, "Name of the new avatar"))
        .child(single_line(palette, &ui.upload_name, cx))
        .child(row().gap(px(space::X10)).child(add).children(why))
        .children(
            intake
                .failure
                .as_ref()
                .map(|failure| caption_in(failure, palette.danger())),
        )
        .child(small(palette, PICTURE_KEPT))
}

/// The persona: plain text for how the avatar speaks, with its size and the suggested text.
fn persona_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (palette, sheet, ui) = (drawing.palette, drawing.sheet, drawing.ui);
    let used = sheet.draft.persona.chars().count();
    let over = used > limits::AVATAR_PERSONA_CHARS;
    let suggest = (!sheet.persona_is_suggestion()).then(|| {
        link(
            cx,
            palette,
            ("avatar-persona-suggest", "Use the suggested text"),
            |this, cx| ui_state::choose(this, cx, |sheet, _| sheet.use_suggested_persona()),
        )
    });
    let size = format!("{used} of {}", limits::AVATAR_PERSONA_CHARS);
    column()
        .gap(px(space::X8))
        .child(editor(
            palette,
            "Persona",
            (&ui.persona, layout::TASK_EDITOR_HEIGHT),
            cx,
        ))
        .child(
            row()
                .gap(px(space::X10))
                .child(caption_in(
                    &size,
                    if over {
                        palette.danger()
                    } else {
                        palette.secondary
                    },
                ))
                .child(spacer())
                .children(suggest),
        )
}

/// The line that says what stops Save or what failed, with Cancel and Save.
fn bar(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (palette, sheet, facts) = (drawing.palette, drawing.sheet, &drawing.facts);
    let failed = sheet.failure.is_some();
    let status = sheet.status_text(facts);
    let can_save = sheet.can_save(facts);
    let cancel = action_button(
        palette,
        "avatar-settings-cancel",
        ("Cancel", false, !sheet.is_saving()),
        cx,
        ui_state::close,
    );
    let save = action_button(
        palette,
        "avatar-settings-save",
        ("Save", true, can_save),
        cx,
        ui_state::save,
    );
    let tone = if failed {
        palette.danger()
    } else {
        palette.secondary
    };
    let line = div()
        .flex_1()
        .min_w_0()
        .children(status.map(|text| caption_in(&text, tone)));
    row()
        .gap(px(space::X10))
        .child(line)
        .child(cancel)
        .child(save)
}
