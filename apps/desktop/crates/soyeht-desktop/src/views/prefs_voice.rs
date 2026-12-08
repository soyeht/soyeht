//! The Voice panel of Preferences, as the Mac's "On-device models" of the avatar's settings: the models
//! the voice loop runs on, each with its size, its license and where it is downloaded from before the
//! person agrees, and an Install, a Cancel and a Remove. Nothing downloads until Install is pressed.
//! The panel is a stack of groups (`voice_group`); the cloud providers will be another group beside
//! the models.

use super::{
    cards::{Role, button},
    preferences::page,
    ui::{OwnPress, Typeface, chrome_text, column, id, row},
};
use crate::{
    neo,
    theme::{Palette, desktop, elevation, radius, space, type_scale},
    voice_models::{INTRO, Row, State, offer_line, progress_line},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, div, prelude::*, px, relative,
    rgb,
};

const SUMMARY: &str = "What the avatar uses to hear you and to speak, on this device.";
const NO_MODELS: &str =
    "Voice models are not available: this window has no folder of its own to keep them in.";
const NOT_COMMERCIAL: &str = "Research use only";

impl Workbench {
    /// The panel opens, or a model changed: the models are looked at again, on a thread of their own.
    pub(crate) fn look_at_voice_models(&self) {
        if let Some(models) = &self.voice_models {
            models.refresh();
        }
    }

    pub(super) fn voice_page(&mut self, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let groups = match self.voice_models.as_ref().map(|models| models.rows()) {
            Some(rows) => vec![self.models_group(&rows, palette, cx)],
            None => vec![
                voice_group(palette, "On-device models", NO_MODELS, Vec::new()).into_any_element(),
            ],
        };
        page(
            palette,
            "Voice",
            Some(SUMMARY),
            None,
            column().gap(px(space::X16)).children(groups),
        )
    }

    /// The on-device models: the intro, then a card for each.
    fn models_group(
        &mut self,
        rows: &[Row],
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cards = rows
            .iter()
            .map(|row| self.model_card(row, palette, cx))
            .collect();
        voice_group(palette, "On-device models", INTRO, cards).into_any_element()
    }

    fn model_card(
        &mut self,
        model: &Row,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = model.entry();
        let index = model.index;
        let key = entry.model.id;
        let license = if entry.model.commercial_use {
            format!("Licence: {}", entry.model.license)
        } else {
            format!("Licence: {} \u{b7} {NOT_COMMERCIAL}", entry.model.license)
        };
        let mut status = column().gap(px(space::X6));
        match &model.state {
            State::Installing {
                fraction,
                cancelling,
            } => {
                status = status.child(progress_bar(palette, *fraction)).child(
                    row()
                        .gap(px(space::X8))
                        .child(
                            note(palette, progress_line(*fraction, entry.model, *cancelling))
                                .flex_1(),
                        )
                        .child(
                            button(id("voice-cancel", key), Role::Secondary, "Cancel", palette)
                                .own_press()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(models) = &this.voice_models {
                                        models.cancel(index);
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            State::Installed => {
                status = status.child(
                    row()
                        .gap(px(space::X8))
                        .child(note(palette, "Installed. Works offline.".to_owned()).flex_1())
                        .child(remove_button(key, index, palette, cx)),
                );
            }
            State::Failed(reason) => {
                status = status
                    .child(
                        div()
                            .chrome()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(rgb(palette.danger()))
                            .child(SharedString::from(reason.clone())),
                    )
                    .child(offer(
                        key,
                        index,
                        "Retry",
                        Role::Secondary,
                        entry.model,
                        palette,
                        cx,
                    ));
            }
            State::NotInstalled => {
                status = status.child(offer(
                    key,
                    index,
                    "Install",
                    Role::Primary,
                    entry.model,
                    palette,
                    cx,
                ));
            }
        }
        status = status.children(model.removal_failure.as_ref().map(|failure| {
            div()
                .chrome()
                .text_size(px(type_scale::CAPTION))
                .text_color(rgb(palette.danger()))
                .child(SharedString::from(format!(
                    "Could not remove it: {failure}"
                )))
        }));
        neo::raised(palette, radius::CONTROL, elevation::TASK_CARD)
            .id(id("voice-model", key))
            .flex()
            .flex_col()
            .gap(px(space::X8))
            .p(px(space::X12))
            .child(
                column()
                    .gap(px(space::X4))
                    .child(
                        chrome_text(FontWeight::BOLD, type_scale::BODY).child(format!(
                            "{} \u{b7} {}",
                            entry.role.label(),
                            entry.model.name
                        )),
                    )
                    .child(
                        div()
                            .chrome()
                            .text_size(px(type_scale::CONTROL))
                            .text_color(rgb(palette.secondary))
                            .child(entry.summary),
                    )
                    .children((!entry.model.commercial_use).then(|| {
                        div()
                            .chrome()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(rgb(palette.warning()))
                            .child(NOT_COMMERCIAL)
                    })),
            )
            .child(status)
            .child(note(palette, license))
            .into_any_element()
    }
}

/// A titled group of the Voice panel: its title, a sentence under it, then its cards. The models are the
/// first group; the cloud providers will be the next.
pub(super) fn voice_group(
    palette: &Palette,
    title: &str,
    intro: &str,
    cards: Vec<AnyElement>,
) -> Div {
    column()
        .gap(px(space::X8))
        .child(
            chrome_text(FontWeight::BOLD, type_scale::BODY)
                .child(SharedString::from(title.to_owned())),
        )
        .child(note(palette, intro.to_owned()))
        .children(cards)
}

/// What a model that is not installed offers: its size and where it comes from, then the button.
fn offer(
    key: &'static str,
    index: usize,
    label: &'static str,
    role: Role,
    model: &soyeht_voice_models::catalogue::PinnedModel,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    column()
        .gap(px(space::X6))
        .child(note(palette, offer_line(model)))
        .child(
            row().child(
                button(id("voice-install", key), role, label, palette)
                    .own_press()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(models) = this.voice_models.clone() {
                            models.install(index);
                        }
                        cx.notify();
                    })),
            ),
        )
}

fn remove_button(
    key: &'static str,
    index: usize,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    button(
        id("voice-remove", key),
        Role::Destructive,
        "Remove download",
        palette,
    )
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
        if let Some(models) = this.voice_models.clone() {
            models.remove(index);
        }
        cx.notify();
    }))
    .into_any_element()
}

fn note(palette: &Palette, text: String) -> Div {
    div()
        .chrome()
        .min_w_0()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.muted))
        .child(SharedString::from(text))
}

/// How far an install is: a track on the page's well, filled in the accent.
fn progress_bar(palette: &Palette, fraction: f32) -> AnyElement {
    div()
        .h(px(desktop::USAGE_BAR_HEIGHT))
        .w_full()
        .rounded_full()
        .bg(rgb(palette.well))
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(rgb(palette.accent)),
        )
        .into_any_element()
}
