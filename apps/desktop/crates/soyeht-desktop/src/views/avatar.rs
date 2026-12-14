//! The avatar's strip above an avatar pane's conversation: the stage, and the two buttons of the
//! pane, one to read the replies aloud and one to talk by voice (ADR 0166, slice 11). The
//! transcript and the composer below it are the agent pane's own; a pane with no voice loop in
//! this build shows the stage and what the avatar does, and no buttons.

use super::{
    cards::{Role, button},
    composer::round_frame,
    ui::{acting, hint, id, row},
};
use crate::{
    assets::Icon,
    avatar::pane::FaceSource,
    avatar_actions,
    theme::{Palette, layout, pane_interior, pane_layout, type_scale},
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

/// The stage's box in the pane's column: its full height, which gives way first when the pane is
/// short, down to the collapsed face. The conversation below keeps what the agent floor measures
/// for it (`transcript_floor`), as on the Apple clients (`AvatarPaneRule.stageHeight`).
fn stage_frame() -> gpui::Div {
    div()
        .w_full()
        .h(px(layout::AVATAR_STAGE_HEIGHT))
        .flex_shrink(1.0)
        .min_h(px(layout::AVATAR_STAGE_COLLAPSED_HEIGHT))
}

/// The least height the transcript of a pane keeps beside the avatar's `strip`: what the agent
/// floor measures for it, so the stage gives way before the conversation does. A pane with no
/// avatar has no strip and keeps nothing.
pub(super) fn transcript_floor(strip: &[AnyElement]) -> gpui::Pixels {
    px(if strip.is_empty() {
        0.0
    } else {
        pane_layout::AGENT_TRANSCRIPT_FIXTURE_HEIGHT
    })
}

/// The avatar's stage and the line under it, as two children of the pane's column, or none for a
/// pane that is not an avatar pane.
pub(super) fn avatar_strip(
    wb: &mut Workbench,
    pane_id: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Option<Vec<AnyElement>> {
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
    Some(vec![
        stage_frame()
            .id(id("avatar-stage", pane_id))
            .bg(rgb(palette.canvas))
            .child(stage)
            .on_click(acting::<ClickEvent>(
                cx,
                pane_id,
                avatar_actions::interrupt_avatar,
            ))
            .into_any_element(),
        row()
            .flex_none()
            .px(px(pane_interior::CARD_PADDING))
            .py(px(pane_interior::TIGHT_SPACING))
            .gap(px(pane_interior::COMPACT_SPACING))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(rgb(
                        if caption.as_ref().is_some_and(|(_, notice)| *notice) {
                            palette.warning()
                        } else {
                            palette.secondary
                        },
                    ))
                    .children(caption.map(|(text, _)| text)),
            )
            .children(remedy.map(|remedy| remedy_button(remedy, pane_id, palette, cx)))
            .child(
                round_frame(
                    &format!("avatar-settings:{pane_id}"),
                    Icon::Sliders,
                    false,
                    palette,
                )
                .tooltip(hint("Avatar settings", palette))
                .on_click(acting::<ClickEvent>(
                    cx,
                    pane_id,
                    avatar_actions::open_avatar_settings_of,
                )),
            )
            .when(can_talk, |controls| {
                controls
                    .child(
                        round_frame(
                            &format!("avatar-speak:{pane_id}"),
                            if aloud { Icon::Volume } else { Icon::VolumeOff },
                            aloud,
                            palette,
                        )
                        .tooltip(hint("Read replies aloud", palette))
                        .on_click(acting::<ClickEvent>(
                            cx,
                            pane_id,
                            avatar_actions::toggle_read_aloud,
                        )),
                    )
                    .child(
                        round_frame(
                            &format!("avatar-voice:{pane_id}"),
                            Icon::Mic,
                            voice_on,
                            palette,
                        )
                        .tooltip(hint(
                            if voice_on {
                                "End the voice conversation"
                            } else {
                                "Talk by voice"
                            },
                            palette,
                        ))
                        .on_click(acting::<ClickEvent>(
                            cx,
                            pane_id,
                            avatar_actions::toggle_avatar_voice,
                        )),
                    )
            })
            .into_any_element(),
    ])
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Length;

    #[test]
    fn the_stage_gives_way_down_to_the_collapsed_face() {
        let mut frame = stage_frame();
        let style = frame.style();
        assert_eq!(
            style.size.height,
            Some(Length::from(px(layout::AVATAR_STAGE_HEIGHT)))
        );
        assert_eq!(
            style.min_size.height,
            Some(Length::from(px(layout::AVATAR_STAGE_COLLAPSED_HEIGHT)))
        );
        assert_eq!(style.flex_shrink, Some(1.0));
        assert_eq!(transcript_floor(&[]), px(0.0));
        let strip = [div().into_any_element()];
        assert_eq!(
            transcript_floor(&strip),
            px(pane_layout::AGENT_TRANSCRIPT_FIXTURE_HEIGHT)
        );
    }
}
