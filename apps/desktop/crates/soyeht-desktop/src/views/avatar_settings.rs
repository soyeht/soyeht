//! The avatar screen of a workspace, as the Mac's sheet draws it (ADR 0166 section 3): the title,
//! the sections in the order of the design (picture, agent, hearing, voice, persona), and the bar
//! with Cancel and Save. What it says and decides is `soyeht_client::avatar_settings`; the hearing
//! and the voice are `avatar_voice_sections`.

use super::{
    avatar_voice_sections as voice,
    harness_menu::{Pick, Picker},
    menus,
    prelude::*,
    sheet,
    ui::{caption, field_well, option_pill},
};
use crate::{
    avatar_settings_ui::{AvatarSheetUi, Choice},
    composer_field::ComposerField,
    theme::{Palette, layout, pane_interior, space, type_scale},
};
use gpui::{Entity, ImageFormat, ImageSource, StyledImage, img};
use soyeht_client::avatar_settings::{Choices, Facts, Sheet};
use soyeht_protocol::{Avatar, limits};
use std::rc::Rc;
use std::sync::Arc;

const TITLE: &str = "Avatar";
const SUBTITLE: &str =
    "Who this workspace talks to: its picture, the agent it thinks with, how it hears and speaks.";
const PICTURE_KEPT: &str = "The picture is kept by your Soyeht engine. You are responsible for the likeness of whoever it shows.";

/// What the sheet is drawn from, read once per frame.
pub(super) struct Drawing<'a> {
    pub palette: &'static Palette,
    pub sheet: &'a Sheet,
    pub facts: Facts<'a>,
    pub ui: &'a AvatarSheetUi,
}

impl Workbench {
    /// The sheet while an avatar screen is open, drawn over the whole window.
    pub(super) fn avatar_settings_sheet(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.avatar_settings_shown() {
            return None;
        }
        self.sync_avatar_fields(cx);
        let choices: Arc<Choices> = self.avatar_choices();
        let (width, height) =
            super::trust_prompt::sheet_extent((self.window.width, self.window.height));
        let drawing = Drawing {
            palette,
            sheet: self.state.avatar_settings()?,
            facts: self.state.avatar_facts(&choices),
            ui: self.avatar_ui.as_ref()?,
        };
        let body = column()
            .gap(px(space::X14))
            .child(self.picture_section(&drawing, cx))
            .child(self.agent_section(&drawing, cx))
            .child(voice::hearing_section(&drawing, cx))
            .child(voice::voice_section(&drawing, cx))
            .child(persona_section(&drawing, cx));
        // The header and the bar stay; the sections between them scroll.
        let card = sheet::card(palette, "avatar-settings")
            .w(px(width))
            .max_h(px(height))
            .text_color(rgb(palette.ink))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sheet::header(
                palette,
                TITLE,
                SUBTITLE,
                close_button("avatar-settings-close", palette).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.close_avatar_settings(cx);
                    },
                )),
            ))
            .child(
                div()
                    .id("avatar-settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(bar(&drawing, cx));
        Some(
            sheet::centered_layer()
                .id("avatar-settings-overlay")
                .occlude()
                .child(card)
                .into_any_element(),
        )
    }

    /// The avatars of the library with their faces, the way in for a new picture, and the name.
    fn picture_section(&self, drawing: &Drawing, cx: &mut Context<Self>) -> Div {
        let Drawing {
            palette,
            sheet,
            facts,
            ui,
        } = drawing;
        let selected = sheet.selected(facts);
        let mut tiles: Vec<AnyElement> = facts
            .avatars
            .iter()
            .map(|avatar| {
                let chosen = selected.is_some_and(|known| known.avatar_id == avatar.avatar_id);
                let key = avatar.avatar_id.clone();
                let tile = tile(palette, avatar, ui, chosen);
                menus::on_pick(tile, cx, move |this, cx| {
                    let choices = this.avatar_choices();
                    if let Some(chosen) = this
                        .state
                        .avatar_facts(&choices)
                        .avatars
                        .iter()
                        .find(|avatar| avatar.avatar_id == key)
                        .cloned()
                    {
                        this.choose_in_avatar_settings(cx, |sheet, choices| {
                            sheet.select(&chosen, choices);
                        });
                    }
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
            section = section.child(small(palette, "Name")).child(text_well(
                palette,
                &ui.name,
                layout::TASK_FIELD_HEIGHT,
            ));
        }
        section
    }

    /// "Thinks with", "Model" and "Effort": the agent the avatar's conversation runs on.
    fn agent_section(&self, drawing: &Drawing, cx: &mut Context<Self>) -> Div {
        let Drawing {
            palette, sheet, ui, ..
        } = drawing;
        let harness = &sheet.draft.harness;
        let catalogue = self.state.catalogue(harness);
        let agent_name = self
            .state
            .harness_name(harness)
            .unwrap_or("Choose an agent")
            .to_owned();
        let mut section = group(palette, "Agent").child(choice_row(
            palette,
            "avatar-agent",
            (Icon::Cpu, "Thinks with"),
            agent_name,
            ui.choice == Some(Choice::Agent),
            Choice::Agent,
            cx,
        ));
        if ui.choice == Some(Choice::Agent) {
            let pick: Pick = Rc::new(|this, id, cx| this.choose_avatar_agent(id, cx));
            let picker = Picker {
                chosen: Some(harness.as_str()),
                ..Picker::default()
            };
            section = section.child(menus::list(self.harness_rows(picker, palette, &pick, cx)));
        }
        let Some(catalogue) = catalogue else {
            return section;
        };
        if !catalogue.models.is_empty() {
            let name = catalogue
                .models
                .iter()
                .find(|model| model.id == sheet.draft.model)
                .map_or("Default".to_owned(), |model| model.name.clone());
            section = section.child(choice_row(
                palette,
                "avatar-model",
                (Icon::Cpu, "Model"),
                name,
                ui.choice == Some(Choice::Model),
                Choice::Model,
                cx,
            ));
            if ui.choice == Some(Choice::Model) {
                let options = catalogue
                    .models
                    .iter()
                    .map(|model| (model.id.clone(), model.name.clone()));
                section = section.child(options_list(
                    palette,
                    "avatar-model",
                    &sheet.draft.model,
                    options,
                    cx,
                    |sheet, id| {
                        id.clone_into(&mut sheet.draft.model);
                    },
                ));
            }
        }
        if let Some(effort) = catalogue.effort_option()
            && !effort.options.is_empty()
        {
            let name = effort
                .options
                .iter()
                .find(|choice| choice.value == sheet.draft.effort)
                .map_or("Default".to_owned(), |choice| choice.name.clone());
            section = section.child(choice_row(
                palette,
                "avatar-effort",
                (Icon::Cpu, "Effort"),
                name,
                ui.choice == Some(Choice::Effort),
                Choice::Effort,
                cx,
            ));
            if ui.choice == Some(Choice::Effort) {
                let options = effort
                    .options
                    .iter()
                    .map(|choice| (choice.value.clone(), choice.name.clone()));
                section = section.child(options_list(
                    palette,
                    "avatar-effort",
                    &sheet.draft.effort,
                    options,
                    cx,
                    |sheet, id| {
                        id.clone_into(&mut sheet.draft.effort);
                    },
                ));
            }
        }
        section
    }
}

/// A heading and what goes under it, the rhythm of every section of the screen.
pub(super) fn group(palette: &Palette, title: &str) -> Div {
    column().gap(px(space::X8)).child(
        chrome_text(FontWeight::BOLD, type_scale::SMALL)
            .text_color(rgb(palette.muted))
            .child(SharedString::from(title.to_uppercase())),
    )
}

/// A line of small text in the secondary ink.
pub(super) fn small(palette: &Palette, text: &str) -> Div {
    caption(palette).child(SharedString::from(text.to_owned()))
}

/// A text field in a well.
pub(super) fn text_well(palette: &Palette, field: &Entity<ComposerField>, height: f32) -> Div {
    field_well(palette, field, height)
        .px(px(space::X14))
        .flex()
        .items_center()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(type_scale::LABEL))
        .child(field.clone())
}

/// A label on the left and, on the right, what is chosen: the pill opens the choices under it.
pub(super) fn choice_row(
    palette: &'static Palette,
    key: &'static str,
    (glyph, title): (Icon, &str),
    value: String,
    open: bool,
    choice: Choice,
    cx: &mut Context<Workbench>,
) -> Div {
    row()
        .gap(px(space::X10))
        .child(
            chrome_text(FontWeight::SEMIBOLD, type_scale::CONTROL)
                .text_color(rgb(palette.secondary))
                .flex_1()
                .child(SharedString::from(title.to_owned())),
        )
        .child(
            option_pill(palette, key, glyph, SharedString::from(value), open).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.toggle_avatar_choice(choice, cx);
                }),
            ),
        )
}

/// The rows of a list of `(id, name)` with the one at `chosen` marked and a "Default" first; a
/// click chooses with `set`.
pub(super) fn options_list(
    palette: &'static Palette,
    key: &'static str,
    chosen: &str,
    options: impl Iterator<Item = (String, String)>,
    cx: &mut Context<Workbench>,
    set: fn(&mut Sheet, &str),
) -> Div {
    let all = std::iter::once((String::new(), "Default".to_owned())).chain(options);
    menus::list(
        all.map(|(id, name)| {
            let item = menus::item(palette, &format!("{key}-{id}"), name, id == chosen);
            menus::on_pick(item, cx, move |this, cx| {
                this.choose_in_avatar_settings(cx, |sheet, _| set(sheet, &id));
            })
        })
        .collect(),
    )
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
            .object_fit(gpui::ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(type_scale::SUBHEADING))
            .text_color(rgb(palette.secondary))
            .child(
                avatar
                    .name
                    .chars()
                    .next()
                    .map_or(String::new(), |c| c.to_uppercase().collect()),
            )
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

/// The "Upload" tile that opens the form for a new picture.
fn upload_tile(palette: &'static Palette, open: bool, cx: &mut Context<Workbench>) -> AnyElement {
    let side = layout::AVATAR_THUMBNAIL_SIZE;
    let plus = div()
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(Icon::Plus, type_scale::SUBHEADING, palette.secondary));
    let tile = tile_frame(
        palette,
        "avatar-upload".to_owned(),
        "Upload",
        plus.into_any_element(),
        open,
    );
    menus::on_pick(tile, cx, |this, cx| {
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
                .border_color(rgb(if chosen { palette.accent } else { palette.well }))
                .child(face),
        )
        .child(
            div()
                .truncate()
                .text_size(px(type_scale::CAPTION))
                .text_color(rgb(palette.ink))
                .child(SharedString::from(title.to_owned())),
        )
}

/// "Upload a picture": choose a file, name it, add it.
fn upload_form(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let Drawing {
        palette,
        sheet,
        facts,
        ui,
    } = drawing;
    let intake = &sheet.intake;
    let blocker = sheet.intake_blocker(facts.avatars.len());
    let choose = sheet::button(
        palette,
        "avatar-upload-choose".into(),
        intake.picture.is_none(),
    )
    .cursor_pointer()
    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_avatar_picture(cx)))
    .child(if intake.picture.is_none() {
        "Choose a picture"
    } else {
        "Choose another"
    });
    let face = intake.face.as_ref().map(|bytes| {
        img(ImageSource::Image(Arc::new(gpui::Image::from_bytes(
            ImageFormat::Png,
            bytes.clone(),
        ))))
        .size(px(layout::AVATAR_THUMBNAIL_SIZE))
        .rounded(px(pane_interior::CARD_RADIUS))
        .object_fit(gpui::ObjectFit::Cover)
    });
    let can_add = blocker.is_none() && !intake.working;
    let add = sheet::button(palette, "avatar-upload-add".into(), can_add)
        .when(can_add, |button| {
            button
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.add_avatar_picture(cx)))
        })
        .when(!can_add, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .child("Add to library");
    column()
        .gap(px(space::X8))
        .child(row().gap(px(space::X10)).children(face).child(choose))
        .child(small(palette, "Name of the new avatar"))
        .child(text_well(
            palette,
            &ui.upload_name,
            layout::TASK_FIELD_HEIGHT,
        ))
        .child(
            row().gap(px(space::X10)).child(add).children(
                (intake.picture.is_some())
                    .then(|| blocker.map(|text| small(palette, &text)))
                    .flatten(),
            ),
        )
        .children(
            intake
                .failure
                .as_ref()
                .map(|failure| caption_in(failure, palette.danger())),
        )
        .child(small(palette, PICTURE_KEPT))
}

/// A line of small text in `color`.
pub(super) fn caption_in(text: &str, color: u32) -> Div {
    div()
        .min_w_0()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(color))
        .child(SharedString::from(text.to_owned()))
}

/// The persona: plain text for how the avatar speaks, with its size and the suggested text.
fn persona_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let Drawing {
        palette, sheet, ui, ..
    } = drawing;
    let used = sheet.draft.persona.chars().count();
    let suggest = (!sheet.persona_is_suggestion()).then(|| {
        row()
            .id("avatar-persona-suggest")
            .cursor_pointer()
            .text_size(px(type_scale::CAPTION))
            .text_color(rgb(palette.accent))
            .child("Use the suggested text")
            .own_press()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.choose_in_avatar_settings(cx, |sheet, _| sheet.use_suggested_persona());
            }))
    });
    group(palette, "Persona")
        .child(
            field_well(palette, &ui.persona, layout::TASK_EDITOR_HEIGHT)
                .px(px(space::X10))
                .py(px(space::X8))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(type_scale::CAPTION))
                .child(ui.persona.clone()),
        )
        .child(
            row()
                .gap(px(space::X10))
                .child(caption_in(
                    &format!("{used} of {}", limits::AVATAR_PERSONA_CHARS),
                    if used > limits::AVATAR_PERSONA_CHARS {
                        palette.danger()
                    } else {
                        palette.muted
                    },
                ))
                .child(spacer())
                .children(suggest),
        )
}

/// The line that says what stops Save or what failed, with Cancel and Save.
fn bar(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let Drawing {
        palette,
        sheet,
        facts,
        ..
    } = drawing;
    let status = sheet.status_text(facts);
    let failed = sheet.failure.is_some();
    let can_save = sheet.can_save(facts);
    let cancel = sheet::button(palette, "avatar-settings-cancel".into(), false)
        .cursor_pointer()
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_avatar_settings(cx)))
        .child("Cancel");
    let save = sheet::button(palette, "avatar-settings-save".into(), can_save)
        .when(can_save, |button| {
            button
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_avatar_settings(cx)))
        })
        .when(!can_save, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .child("Save");
    row()
        .gap(px(space::X10))
        .child(div().flex_1().min_w_0().children(status.map(|text| {
            caption_in(
                &text,
                if failed {
                    palette.danger()
                } else {
                    palette.secondary
                },
            )
        })))
        .child(cancel)
        .child(save)
}
