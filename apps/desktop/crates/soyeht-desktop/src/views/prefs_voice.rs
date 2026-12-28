//! The Voice panel of Preferences, as the Mac's "On-device models" of the avatar's settings: the models
//! the voice loop runs on, each with its size, its license and where it is downloaded from before the
//! person agrees, and an Install, a Cancel and a Remove. Nothing downloads until Install is pressed.
//! The panel is a stack of groups (`voice_group`); the cloud providers are another group beside
//! the models (`prefs_voice_cloud`).

use super::cards::Role;
use super::preferences::page;
use super::sheet::role_button;
use super::ui::{column, id, row};
use crate::theme::{Palette, desktop, space, type_scale};
use crate::voice_models::{Entry, INTRO, Row, State, VoiceModels, offer_line, progress_line};
use crate::workbench::Workbench;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px,
    relative, rgb,
};
use soyeht_protocol::client_policy;
use std::sync::Arc;

const SUMMARY: &str = "What the avatar uses to hear you and to speak, on this device.";
const NO_MODELS: &str =
    "Voice models are not available: this window has no folder of its own to keep them in.";
const NOT_COMMERCIAL: &str = "Research use only";
pub(super) const WAITING: &str = "Another download is running. Install it when that one ends.";

/// The Voice page: the groups of voice settings, the models first.
pub(super) fn voice_page(
    wb: &mut Workbench,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let models = wb.voice_models.clone();
    let page_body = match models {
        Some(models) => {
            let mut cards: Vec<AnyElement> = models
                .rows()
                .iter()
                .map(|model| model_card(model, palette, cx))
                .collect();
            cards.push(super::prefs_voice_runtime::runtime_card(
                &models.runtime_row(),
                palette,
                cx,
            ));
            let installs = voice_group(palette, "On-device models", INTRO, cards);
            let cloud = super::prefs_voice_cloud::cloud_group(wb, &models, palette, cx);
            column().gap(px(space::X14)).child(installs).child(cloud)
        }
        None => column().child(voice_group(
            palette,
            "On-device models",
            NO_MODELS,
            Vec::new(),
        )),
    };
    page(palette, "Voice", Some(SUMMARY), None, page_body)
}

/// A titled group of the Voice panel: its title, a sentence under it, then its cards. The models are the
/// first group; the cloud providers are the next.
pub(super) fn voice_group(
    palette: &Palette,
    title: &str,
    intro: &str,
    cards: Vec<AnyElement>,
) -> Div {
    column()
        .gap(px(space::X8))
        .child(heading(title.to_owned()))
        .child(caption(intro, palette.secondary))
        .children(cards)
}

/// One model: what it is, its licence, and what its state offers.
fn model_card(model: &Row, palette: &'static Palette, cx: &mut Context<Workbench>) -> AnyElement {
    let entry = model.entry;
    let key = entry.model.id;
    let status = match &model.state {
        State::Installing {
            fraction,
            cancelling,
        } => installing(entry, *fraction, *cancelling, palette, cx),
        State::Installed => installed(entry, palette, cx),
        State::Failed(reason) => failed(model, reason, palette, cx),
        State::NotInstalled => offer(model, "Install", Role::Primary, palette, cx),
    };
    let removal = model
        .removal_failure
        .as_ref()
        .map(|failure| caption(&format!("Could not remove it: {failure}"), palette.danger()));
    let commercial = entry.model.commercial_use;
    let licence = if commercial {
        format!("Licence: {}", entry.model.license)
    } else {
        format!("Licence: {} \u{b7} {NOT_COMMERCIAL}", entry.model.license)
    };
    card(palette, id("voice-model", key))
        .child(
            column()
                .gap(px(space::X4))
                .child(heading(format!(
                    "{} \u{b7} {}",
                    entry.role.label(),
                    entry.model.name
                )))
                .child(caption(entry.summary, palette.secondary))
                .children((!commercial).then(|| caption(NOT_COMMERCIAL, palette.warning()))),
        )
        .child(status)
        .children(removal)
        .child(caption(&licence, palette.secondary))
        .into_any_element()
}

/// A button of the voice models: `action` runs on the models of the window when it is pressed, then
/// the window is drawn again.
pub(super) fn action_button(
    key: SharedString,
    role: Role,
    label: &'static str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    action: impl Fn(&Arc<VoiceModels>) + 'static,
) -> Stateful<Div> {
    role_button(palette, key, role)
        .child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(models) = this.voice_models.clone() {
                action(&models);
            }
            cx.notify();
        }))
}

/// Two parts of a state, one under the other.
pub(super) fn stacked(upper: impl IntoElement, lower: impl IntoElement) -> Div {
    column().gap(px(space::X6)).child(upper).child(lower)
}

/// A line of `color` that takes the width, with the buttons at its end.
pub(super) fn line_with(
    text: &str,
    color: u32,
    buttons: impl IntoIterator<Item = Stateful<Div>>,
) -> Div {
    buttons.into_iter().fold(
        row()
            .gap(px(space::X8))
            .child(caption(text, color).flex_1()),
        |line, button| line.child(button),
    )
}

/// A model whose install runs: the bar, and what it says with a Cancel.
fn installing(
    entry: &'static Entry,
    fraction: f32,
    cancelling: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let key = entry.model.id;
    let said = progress_line(fraction, entry.model, cancelling);
    let cancel = action_button(
        id("voice-cancel", key),
        Role::Secondary,
        "Cancel",
        palette,
        cx,
        move |models| models.cancel(entry),
    );
    stacked(
        progress_bar(palette, fraction),
        line_with(&said, palette.secondary, [cancel]),
    )
}

/// The button that takes a model's downloaded files off the disk.
fn remove_button(
    entry: &'static Entry,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    action_button(
        id("voice-remove", entry.model.id),
        Role::Destructive,
        "Remove download",
        palette,
        cx,
        move |models| models.remove(entry),
    )
}

/// A model that is installed: what that means, and the button that takes it away.
fn installed(entry: &'static Entry, palette: &'static Palette, cx: &mut Context<Workbench>) -> Div {
    line_with(
        "Installed. Works offline.",
        palette.secondary,
        [remove_button(entry, palette, cx)],
    )
}

/// An install that ended badly: why, and a Retry.
fn failed(
    model: &Row,
    reason: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    stacked(
        caption(reason, palette.danger()),
        offer(model, client_policy::RETRY, Role::Secondary, palette, cx),
    )
}

/// What a model that is not installed offers: its size and where it comes from, then the button, or
/// the wait while another download writes the runtime folder.
fn offer(
    model: &Row,
    label: &'static str,
    role: Role,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let entry = model.entry;
    let remove = model.partial.then(|| remove_button(entry, palette, cx));
    let end = if model.busy {
        line_with(WAITING, palette.secondary, remove)
    } else {
        let install = action_button(
            id("voice-install", entry.model.id),
            role,
            label,
            palette,
            cx,
            move |models| models.install(entry),
        );
        row().gap(px(space::X8)).child(install).children(remove)
    };
    stacked(
        caption(
            &offer_line(entry.model, model.runtime.as_ref()),
            palette.secondary,
        ),
        end,
    )
}

/// The semibold line over a group or a row.
pub(super) fn heading(text: String) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(type_scale::CAPTION))
        .child(SharedString::from(text))
}

/// A line of small text in `color`.
pub(super) fn caption(text: &str, color: u32) -> Div {
    div()
        .min_w_0()
        .text_color(rgb(color))
        .text_size(px(type_scale::CONTROL))
        .child(SharedString::from(text.to_owned()))
}

/// The row of a model: no card, a hairline under it.
pub(super) fn card(palette: &Palette, key: SharedString) -> Stateful<Div> {
    div()
        .id(key)
        .py(px(space::X12))
        .border_b_1()
        .border_color(rgb(palette.well))
        .flex()
        .flex_col()
        .gap(px(space::X8))
}

/// How far an install is: a track on the page's well, filled in the accent.
pub(super) fn progress_bar(palette: &Palette, fraction: f32) -> Div {
    let fill = div()
        .h_full()
        .rounded_full()
        .bg(rgb(palette.accent))
        .w(relative(fraction.clamp(0.0, 1.0)));
    div()
        .bg(rgb(palette.well))
        .rounded_full()
        .h(px(desktop::USAGE_BAR_HEIGHT))
        .w_full()
        .child(fill)
}
