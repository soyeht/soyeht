//! The avatar of an avatar pane, at the left of its conversation or above it: the stage as a
//! rounded square, and under it the pane's buttons, one to talk by voice, one to read the replies
//! aloud and the avatar's settings (ADR 0166, slice 11). The transcript and the composer beside it
//! are the agent pane\'s own; a pane with no voice loop in this build shows the stage and what the
//! avatar does, and no voice buttons.

use super::{
    cards::{Role, button},
    composer::round_frame,
    ui::{acting, column, hint, id, row},
};
use crate::{
    assets::Icon,
    avatar::pane::FaceSource,
    avatar_actions,
    theme::{Palette, pane_interior, radius, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};
use soyeht_voice::{Remedy, caption};

/// The button beside the caption that takes the person to the page that fixes what the caption says
/// (the system's settings, or an official download): `Remedy`.
fn remedy_button(
    remedy: Remedy,
    pane_id: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let address = remedy.address;
    button(
        id("avatar-remedy", pane_id),
        Role::Secondary,
        remedy.label,
        palette,
    )
    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.open_url(&address)))
    .into_any_element()
}

/// The avatar of an avatar pane: a rounded square of `side` points, the line of what it is doing
/// (with the button that fixes what the line says, when there is one), and under them the voice
/// buttons: settings, reading replies aloud and talking. Nothing for a pane that is not an avatar
/// pane. The pane puts it to the left of its conversation, or above it
/// (`soyeht_client::pane_header::avatar_dock`).
pub(super) fn avatar_dock(
    wb: &mut Workbench,
    pane_id: &str,
    side: f32,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let ui = wb.panes.get(pane_id)?.avatar.as_ref()?;
    let conversation = ui.conversation.borrow();
    let (can_talk, voice_on, aloud) = (
        conversation.can_talk(),
        conversation.voice_on(),
        conversation.speak_replies(),
    );
    let caption = caption(conversation.face(), conversation.notice());
    let remedy = conversation.remedy();
    drop(conversation);
    // What the engine says of the avatar's face stands in for one this device does not have yet.
    let no_face = wb.state.avatar_face_caption(&ui.avatar_id);
    let stage = match &ui.face {
        FaceSource::Ready(stage) => div().size_full().child(stage.clone()).into_any_element(),
        FaceSource::Unasked | FaceSource::Loading { .. } => div().into_any_element(),
        FaceSource::Missing => note(no_face, palette),
        FaceSource::Failed => note("The avatar could not be loaded", palette),
    };
    let notice = caption.as_ref().is_some_and(|(_, notice)| *notice);
    let caption_line = caption.map(|(text, _)| text);
    let button = |name: &str, glyph: Icon, lit: bool, tip: &'static str| {
        round_frame(&format!("{name}:{pane_id}"), glyph, lit, palette).tooltip(hint(tip, palette))
    };
    Some(
        column()
            .flex_none()
            .w(px(side))
            .gap(px(pane_interior::COMPACT_SPACING))
            .child(
                div()
                    .id(id("avatar-stage", pane_id))
                    .size(px(side))
                    .rounded(px(radius::CARD))
                    .overflow_hidden()
                    .bg(rgb(palette.face))
                    .child(stage)
                    .on_click(acting::<ClickEvent>(
                        cx,
                        pane_id,
                        avatar_actions::interrupt_avatar,
                    )),
            )
            .children((caption_line.is_some() || remedy.is_some()).then(|| {
                row()
                    .gap(px(pane_interior::COMPACT_SPACING))
                    .justify_center()
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(rgb(if notice {
                                palette.warning()
                            } else {
                                palette.secondary
                            }))
                            .children(caption_line),
                    )
                    .children(remedy.map(|remedy| remedy_button(remedy, pane_id, palette, cx)))
            }))
            .child(
                row()
                    .gap(px(pane_interior::COMPACT_SPACING))
                    .justify_center()
                    .when(can_talk, |controls| {
                        controls
                            .child(
                                button(
                                    "avatar-voice",
                                    Icon::Mic,
                                    voice_on,
                                    if voice_on {
                                        "End the voice conversation"
                                    } else {
                                        "Talk by voice"
                                    },
                                )
                                .on_click(acting::<ClickEvent>(
                                    cx,
                                    pane_id,
                                    avatar_actions::toggle_avatar_voice,
                                )),
                            )
                            .child(
                                button(
                                    "avatar-speak",
                                    if aloud { Icon::Volume } else { Icon::VolumeOff },
                                    aloud,
                                    "Read replies aloud",
                                )
                                .on_click(acting::<ClickEvent>(
                                    cx,
                                    pane_id,
                                    avatar_actions::toggle_read_aloud,
                                )),
                            )
                    })
                    .child(
                        button("avatar-settings", Icon::Sliders, false, "Avatar settings")
                            .on_click(acting::<ClickEvent>(
                                cx,
                                pane_id,
                                avatar_actions::open_avatar_settings_of,
                            )),
                    ),
            )
            .into_any_element(),
    )
}

/// A line in the middle of the stage's place.
fn note(text: impl Into<gpui::SharedString>, palette: &Palette) -> AnyElement {
    row()
        .size_full()
        .justify_center()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.secondary))
        .child(text.into())
        .into_any_element()
}
