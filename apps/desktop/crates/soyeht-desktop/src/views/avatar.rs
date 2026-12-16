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
    StatefulInteractiveElement, Styled, div, px, rgb,
};
use soyeht_voice::{Remedy, caption};

/// The voice buttons in a row under the avatar: settings, reading aloud and talking.
const VOICE_BUTTONS: f32 = 3.0;

/// The width of the row of voice buttons: the avatar is not narrower, or they are squeezed.
pub(super) fn controls_width() -> f32 {
    VOICE_BUTTONS * crate::theme::composer::CONTROL_HEIGHT
        + (VOICE_BUTTONS - 1.0) * pane_interior::COMPACT_SPACING
}

/// The button under the caption that takes the person to the page that fixes what the caption says
/// (the system's settings, or an official download): `Remedy`.
fn remedy_button(
    remedy: Remedy,
    pane_id: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let address = remedy.address;
    remedy_pill(&id("avatar-remedy", pane_id), remedy.label, palette)
        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.open_url(&address)))
        .into_any_element()
}

/// The frame of that button: one line, cut with an ellipsis where the avatar is narrower than the
/// label.
pub(super) fn remedy_pill(
    key: &gpui::SharedString,
    label: &str,
    palette: &Palette,
) -> gpui::Stateful<gpui::Div> {
    button(key.clone(), Role::Secondary, label.to_owned(), palette)
        .line_height(ui_line())
        .truncate()
}

/// The line of what the avatar is doing and, on a line of its own under it, the button that fixes
/// what the line says. Each is as wide as its text up to the width the column has.
pub(super) fn caption_block(
    line: Option<String>,
    notice: bool,
    remedy: Option<AnyElement>,
    palette: &Palette,
) -> gpui::Div {
    column()
        .min_w_0()
        .items_center()
        .gap(px(pane_interior::COMPACT_SPACING))
        .children(line.map(|line| {
            div()
                .max_w_full()
                .truncate()
                .line_height(ui_line())
                .text_size(px(type_scale::CAPTION))
                .text_color(rgb(if notice {
                    palette.warning()
                } else {
                    palette.secondary
                }))
                .child(line)
        }))
        .children(remedy.map(|remedy| div().max_w_full().child(remedy)))
}

/// The line height of the avatar's caption and of its button: the height `needs.under` counts.
fn ui_line() -> gpui::DefiniteLength {
    gpui::relative(crate::theme::desktop::LINE_HEIGHT_UI)
}

/// The height of the remedy button's line: the pill's text and its padding.
pub(super) fn remedy_height() -> f32 {
    type_scale::CONTROL * crate::theme::desktop::LINE_HEIGHT_UI
        + 2.0 * pane_interior::PILL_VERTICAL_PADDING
}

/// The avatar of an avatar pane: a rounded square of `side` points, the line of what it is doing
/// (with the button that fixes what the line says, when there is one), and under them the voice
/// buttons: settings, reading replies aloud and talking. Nothing for a pane that is not an avatar
/// pane. The pane puts it to the left of its conversation, or above it
/// (`soyeht_client::pane_header::avatar_place`); in a `compact` place the line and the buttons
/// stand beside the square, not under it.
pub(super) fn avatar_dock(
    wb: &mut Workbench,
    pane_id: &str,
    (side, compact): (f32, bool),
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
    let stage = div()
        .id(id("avatar-stage", pane_id))
        .size(px(side))
        .flex_none()
        .rounded(px(radius::CARD))
        .overflow_hidden()
        .bg(rgb(palette.face))
        .child(stage)
        .on_click(acting::<ClickEvent>(
            cx,
            pane_id,
            avatar_actions::interrupt_avatar,
        ));
    let caption = (caption_line.is_some() || remedy.is_some()).then(|| {
        let remedy = remedy.map(|remedy| remedy_button(remedy, pane_id, palette, cx));
        caption_block(caption_line, notice, remedy, palette)
    });
    let controls = voice_buttons(pane_id, (can_talk, voice_on, aloud), palette, cx);
    let gap = px(pane_interior::COMPACT_SPACING);
    Some(if compact {
        row()
            .flex_none()
            .items_center()
            .gap(gap)
            .child(stage)
            .child(
                column()
                    .min_w_0()
                    .gap(gap)
                    .children(caption)
                    .child(controls),
            )
            .into_any_element()
    } else {
        under_column(side, stage, caption, controls).into_any_element()
    })
}

/// The voice buttons of an avatar: talk and read aloud when this build has a voice loop, and
/// always the avatar's settings.
fn voice_buttons(
    pane_id: &str,
    (can_talk, voice_on, aloud): (bool, bool, bool),
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let button = |name: &str, glyph: Icon, lit: bool, tip: &'static str| {
        round_frame(&format!("{name}:{pane_id}"), glyph, lit, palette).tooltip(hint(tip, palette))
    };
    let mut buttons = Vec::new();
    if can_talk {
        let voice_tip = if voice_on {
            "End the voice conversation"
        } else {
            "Talk by voice"
        };
        let aloud_glyph = if aloud { Icon::Volume } else { Icon::VolumeOff };
        buttons.push(
            button("avatar-voice", Icon::Mic, voice_on, voice_tip)
                .on_click(acting::<ClickEvent>(
                    cx,
                    pane_id,
                    avatar_actions::toggle_avatar_voice,
                ))
                .into_any_element(),
        );
        buttons.push(
            button("avatar-speak", aloud_glyph, aloud, "Read replies aloud")
                .on_click(acting::<ClickEvent>(
                    cx,
                    pane_id,
                    avatar_actions::toggle_read_aloud,
                ))
                .into_any_element(),
        );
    }
    buttons.push(
        button("avatar-settings", Icon::Sliders, false, "Avatar settings")
            .on_click(acting::<ClickEvent>(
                cx,
                pane_id,
                avatar_actions::open_avatar_settings_of,
            ))
            .into_any_element(),
    );
    voice_row(buttons).into_any_element()
}

/// The buttons side by side, in the middle of the width they have.
pub(super) fn voice_row(buttons: Vec<AnyElement>) -> gpui::Div {
    row()
        .gap(px(pane_interior::COMPACT_SPACING))
        .justify_center()
        .children(buttons)
}

/// What is under the avatar when it has the room: the square, its line and its buttons, in a
/// column as wide as the square.
pub(super) fn under_column(
    side: f32,
    stage: impl IntoElement,
    caption: Option<gpui::Div>,
    controls: impl IntoElement,
) -> gpui::Div {
    column()
        .flex_none()
        .w(px(side))
        .gap(px(pane_interior::COMPACT_SPACING))
        .child(stage)
        .children(caption)
        .child(controls)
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
