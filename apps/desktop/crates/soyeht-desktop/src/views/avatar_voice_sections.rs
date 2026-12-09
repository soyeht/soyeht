//! The hearing and the voice of the avatar screen: the providers of the voice catalogue that work on
//! this device now, each with what the person must know before choosing it, then the language of the
//! hearing and the voice of the speech (ADR 0166 section 8). The list is the catalogue's, as
//! `voice_choices` makes it; this knows no provider by name.

use super::{
    avatar_settings::{Drawing, caption_in, choice_row, group, small},
    menus,
    prelude::*,
};
use crate::{
    avatar_settings_ui::Choice,
    theme::{Palette, pane_interior, space, type_scale},
};
use soyeht_client::avatar_settings::ProviderRow;

/// Under each list of choices: the lists show what works now.
const MORE_CHOICES: &str = "Only what works on this device is listed. Install a model in Preferences, under Voice, for more.";

/// Its model is not installed yet, and the chosen provider needs it.
const MODEL_NOT_READY: &str =
    "Its model is not ready. Install it in Preferences, under Voice, or choose another.";

/// The language the provider chooses by itself.
const AUTOMATIC: &str = "Automatic";

/// How the avatar hears: the recognizers of the catalogue, the language of the chosen one.
pub(super) fn hearing_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let Drawing {
        palette,
        sheet,
        facts,
        ui,
    } = drawing;
    let chosen = sheet.draft.hearing_provider.as_str();
    let mut section = group(palette, "Hearing");
    for row in facts.choices.hearing_choices(chosen) {
        let id = row.id.clone();
        section = section.child(provider_card(
            palette,
            "avatar-hearing",
            &row,
            row.id == chosen,
            cx,
            move |this, cx| {
                this.choose_in_avatar_settings(cx, |sheet, choices| {
                    sheet.choose_hearing(&id, choices)
                });
            },
        ));
    }
    section = section.child(small(palette, MORE_CHOICES));
    let languages = facts
        .choices
        .hearing_option(chosen)
        .map(|option| option.languages.clone())
        .unwrap_or_default();
    if languages.is_empty() {
        return section;
    }
    let value = if sheet.draft.hearing_language.is_empty() {
        AUTOMATIC.to_owned()
    } else {
        sheet.draft.hearing_language.clone()
    };
    section = section.child(choice_row(
        palette,
        "avatar-hearing-language",
        (Icon::Mic, "Language"),
        value,
        ui.choice == Some(Choice::Language),
        Choice::Language,
        cx,
    ));
    if ui.choice == Some(Choice::Language) {
        let rows = std::iter::once((String::new(), AUTOMATIC.to_owned()))
            .chain(languages.into_iter().map(|tag| (tag.clone(), tag)))
            .map(|(tag, name)| {
                let item = menus::item(
                    palette,
                    &format!("avatar-language-{tag}"),
                    name,
                    tag == sheet.draft.hearing_language,
                );
                menus::on_pick(item, cx, move |this, cx| {
                    this.choose_in_avatar_settings(cx, |sheet, _| {
                        tag.clone_into(&mut sheet.draft.hearing_language);
                    });
                })
            })
            .collect();
        section = section.child(menus::list(rows));
    }
    section
}

/// How the avatar speaks: the synthesizers of the catalogue, and the voice of the chosen one.
pub(super) fn voice_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let Drawing {
        palette,
        sheet,
        facts,
        ui,
    } = drawing;
    let chosen = sheet.draft.voice_provider.as_str();
    let mut section = group(palette, "Voice");
    for row in facts.choices.voice_choices(chosen) {
        let id = row.id.clone();
        section = section.child(provider_card(
            palette,
            "avatar-voice",
            &row,
            row.id == chosen,
            cx,
            move |this, cx| {
                this.choose_in_avatar_settings(cx, |sheet, choices| {
                    sheet.choose_voice_provider(&id, choices);
                });
            },
        ));
    }
    section = section.child(small(palette, MORE_CHOICES));
    let voices = facts
        .choices
        .voice_option(chosen)
        .map(|option| option.voices.clone())
        .unwrap_or_default();
    if voices.is_empty() {
        return section;
    }
    let value = voices
        .iter()
        .find(|voice| voice.id == sheet.draft.voice_id)
        .map_or("Default".to_owned(), |voice| voice.name.clone());
    section = section.child(choice_row(
        palette,
        "avatar-voice-choice",
        (Icon::Volume, "Voice"),
        value,
        ui.choice == Some(Choice::Voice),
        Choice::Voice,
        cx,
    ));
    if ui.choice == Some(Choice::Voice) {
        let rows = voices
            .into_iter()
            .map(|voice| {
                let item = menus::item(
                    palette,
                    &format!("avatar-voice-{}", voice.id),
                    format!("{} \u{b7} {}", voice.name, voice.language),
                    voice.id == sheet.draft.voice_id,
                );
                menus::on_pick(item, cx, move |this, cx| {
                    this.choose_in_avatar_settings(cx, |sheet, _| {
                        voice.id.clone_into(&mut sheet.draft.voice_id);
                    });
                })
            })
            .collect();
        section = section.child(menus::list(rows));
    }
    section
}

/// One provider: a mark of whether it is the chosen one, its name and what it is, then what the
/// person must know (why it cannot run here, its terms, what it sends, that its model is missing).
fn provider_card(
    palette: &'static Palette,
    kind: &'static str,
    row: &ProviderRow,
    chosen: bool,
    cx: &mut Context<Workbench>,
    pick: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    let mark = icon(
        if chosen { Icon::Check } else { Icon::Circle },
        crate::theme::desktop::INLINE_GLYPH,
        if chosen {
            palette.accent
        } else {
            palette.secondary
        },
    );
    let usable = row.is_usable();
    let heading = row_frame(palette, format!("{kind}-{}", row.id), usable, chosen)
        .child(mark)
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(palette.ink))
                        .child(SharedString::from(row.name.clone())),
                )
                .child(caption_in(&row.summary, palette.secondary)),
        );
    let heading = if usable {
        menus::on_pick(heading, cx, pick)
    } else {
        heading.into_any_element()
    };
    let notes = [
        row.unavailable_reason
            .as_deref()
            .map(|reason| (reason, palette.secondary)),
        row.license_label
            .as_deref()
            .map(|label| (label, palette.warning())),
        row.disclosure.as_deref().map(|text| (text, palette.muted)),
        (row.unavailable_reason.is_none() && row.needs_model)
            .then_some((MODEL_NOT_READY, palette.secondary)),
    ];
    column()
        .gap(px(space::X4))
        .child(heading)
        .children(
            notes
                .into_iter()
                .flatten()
                .map(|(text, color)| caption_in(text, color).px(px(space::X10))),
        )
        .into_any_element()
}

/// The row of a provider on the well, dimmed while it cannot be chosen.
fn row_frame(palette: &Palette, key: String, usable: bool, chosen: bool) -> gpui::Stateful<Div> {
    let frame = row()
        .id(SharedString::from(key))
        .gap(px(space::X10))
        .items_start()
        .px(px(space::X10))
        .py(px(space::X6))
        .rounded(px(pane_interior::CARD_RADIUS))
        .text_size(px(type_scale::CONTROL))
        .bg(rgb(if chosen { palette.well } else { palette.face }));
    if usable {
        frame.cursor_pointer()
    } else {
        frame.opacity(pane_interior::DISABLED_OPACITY)
    }
}
