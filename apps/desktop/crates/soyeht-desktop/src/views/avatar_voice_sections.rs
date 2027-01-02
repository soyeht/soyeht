//! The hearing and the voice of the avatar screen: the providers of the voice catalogue that work on
//! this device now, each with what the person must know before choosing it, then the language of the
//! hearing and the voice of the speech (ADR 0166 section 8). The list is the catalogue's, as
//! `voice_choices` makes it; this knows no provider by name.

use super::{
    avatar_settings::{Drawing, action_button, caption_in, group, small},
    menus,
    option_row::{Detail, detail_rows},
    prelude::*,
};
use crate::{
    avatar_settings_ui::{self as ui_state, Choice},
    avatar_voice_test::{self, TestState},
    theme::{Palette, desktop, pane_interior, space, type_scale},
};
use soyeht_client::avatar_settings::{Choices, ProviderRow, Sheet, language_name};

/// Under each list of choices: the lists show what works now.
const MORE_CHOICES: &str = "Only what works on this device is listed. Install a model in Preferences, under Voice, for more.";

/// In place of a list with nothing in it.
const NO_CHOICES: &str = "Nothing is installed yet. Install a model in Preferences, under Voice.";

/// Its model is not installed yet, and the chosen provider needs it.
const MODEL_NOT_READY: &str =
    "Its model is not ready. Install it in Preferences, under Voice, or choose another.";

/// The language the provider chooses by itself.
const AUTOMATIC: &str = "Automatic";

/// What the two lists differ in: their title, what a click chooses and the row under them.
struct Providers<'a> {
    title: &'static str,
    kind: &'static str,
    rows: Vec<ProviderRow>,
    chosen: &'a str,
    pick: fn(&mut Sheet, &str, &Choices),
}

/// How the avatar hears: the recognizers of the catalogue, the language of the chosen one.
pub(super) fn hearing_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (sheet, facts) = (drawing.sheet, &drawing.facts);
    let chosen = sheet.draft.hearing_provider.as_str();
    let section = providers(
        drawing,
        Providers {
            title: "Hearing",
            kind: "avatar-hearing",
            rows: facts.choices.hearing_choices(chosen),
            chosen,
            pick: Sheet::choose_hearing,
        },
        cx,
    );
    let languages = facts
        .choices
        .hearing_option(chosen)
        .map(|option| option.languages.clone())
        .unwrap_or_default();
    let language = Detail {
        key: "avatar-hearing-language",
        title: (Icon::Mic, "Language"),
        choice: Choice::Language,
        chosen: &sheet.draft.hearing_language,
        first: Some(AUTOMATIC),
        entries: languages
            .into_iter()
            .map(|tag| {
                let name = language_name(&tag);
                (tag, name)
            })
            .collect(),
        set: |sheet, tag| tag.clone_into(&mut sheet.draft.hearing_language),
    };
    detail_rows(section, drawing, language, cx)
}

/// How the avatar speaks: the synthesizers of the catalogue, and the voice of the chosen one.
pub(super) fn voice_section(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let (sheet, facts) = (drawing.sheet, &drawing.facts);
    let chosen = sheet.draft.voice_provider.as_str();
    let section = providers(
        drawing,
        Providers {
            title: "Voice",
            kind: "avatar-voice",
            rows: facts.choices.voice_choices(chosen),
            chosen,
            pick: Sheet::choose_voice_provider,
        },
        cx,
    );
    let voices = facts
        .choices
        .voice_option(chosen)
        .map(|option| option.voices.clone())
        .unwrap_or_default();
    let voice = Detail {
        key: "avatar-voice-choice",
        title: (Icon::Volume, "Voice"),
        choice: Choice::Voice,
        chosen: &sheet.draft.voice_id,
        first: None,
        entries: voices
            .into_iter()
            .map(|voice| {
                (
                    voice.id,
                    format!("{} \u{b7} {}", voice.name, voice.language),
                )
            })
            .collect(),
        set: |sheet, id| id.clone_into(&mut sheet.draft.voice_id),
    };
    let section = detail_rows(section, drawing, voice, cx);
    section.child(test_row(drawing, cx))
}

/// "Test voice": speaks the sample line, and says why when it could not.
fn test_row(drawing: &Drawing, cx: &mut Context<Workbench>) -> Div {
    let palette = drawing.palette;
    let state = &drawing.ui.voice_test.state;
    let label = if *state == TestState::Speaking {
        "Stop"
    } else {
        "Test voice"
    };
    let button = action_button(
        palette,
        "avatar-voice-test",
        (label, false, true),
        cx,
        avatar_voice_test::toggle,
    );
    let failure = match state {
        TestState::Failed(reason) => Some(caption_in(reason, palette.danger())),
        _ => None,
    };
    row()
        .gap(px(space::X10))
        .child(button)
        .child(div().flex_1().min_w_0().children(failure))
}

/// A titled list of providers, with the sentence that says what it lists.
fn providers(drawing: &Drawing, list: Providers, cx: &mut Context<Workbench>) -> Div {
    let palette = drawing.palette;
    let mut section = group(palette, list.title);
    for row in &list.rows {
        let (id, pick) = (row.id.clone(), list.pick);
        section = section.child(provider_card(
            palette,
            list.kind,
            row,
            row.id == list.chosen,
            cx,
            move |this, cx| {
                ui_state::choose(this, cx, |sheet, choices| pick(sheet, &id, choices));
            },
        ));
    }
    let note = if list.rows.is_empty() {
        NO_CHOICES
    } else {
        MORE_CHOICES
    };
    section.child(small(palette, note))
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
    let mark = if chosen {
        (Icon::Check, palette.accent)
    } else {
        (Icon::Circle, palette.secondary)
    };
    let usable = row.is_usable();
    let heading = row_frame(palette, format!("{kind}-{}", row.id), usable, chosen)
        .child(icon(mark.0, desktop::INLINE_GLYPH, mark.1))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(
                    div()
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
        row.disclosure
            .as_deref()
            .map(|text| (text, palette.secondary)),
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
        .rounded(px(pane_interior::CARD_RADIUS))
        .text_size(px(type_scale::CONTROL))
        .px(px(space::X10))
        .py(px(space::X6))
        .font_weight(if chosen {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        });
    if usable {
        frame
            .cursor_pointer()
            .hover(|style| style.bg(rgb(palette.hover)))
    } else {
        frame.opacity(pane_interior::DISABLED_OPACITY)
    }
}
