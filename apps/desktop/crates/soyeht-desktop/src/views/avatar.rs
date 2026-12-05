//! The avatar's strip above an avatar pane's conversation: the stage, and the two buttons of the
//! pane, one to read the replies aloud and one to talk by voice (ADR 0166, slice 11). The
//! transcript and the composer below it are the agent pane's own; a pane with no voice loop in
//! this build shows the stage and what the avatar does, and no buttons.

use super::ui::{OwnPress, column, hint, icon, id, row};
use crate::{
    assets::Icon,
    avatar::pane::FaceSource,
    theme::{Palette, composer, desktop, layout, pane_interior, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};
use soyeht_voice::Face;

/// What the line under the stage says, and whether it is a notice: why the voice is not running,
/// or what the avatar is doing. Nothing while it is idle: the conversation below is the place for
/// words.
pub(super) fn caption_text(face: Face, notice: Option<&str>) -> Option<(String, bool)> {
    if let Some(notice) = notice {
        return Some((notice.to_owned(), true));
    }
    let word = match face {
        Face::Idle => return None,
        Face::Listening => "Listening",
        Face::Thinking => "Thinking",
        Face::Speaking => "Speaking",
    };
    Some((word.to_owned(), false))
}

impl Workbench {
    /// The strip of an avatar pane, or nothing for a pane that is not one.
    pub(super) fn avatar_strip(
        &mut self,
        pane_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ui = self.panes.get(pane_id)?.avatar.as_ref()?;
        let conversation = ui.conversation.borrow();
        let (can_talk, voice_on, aloud) = (
            conversation.can_talk(),
            conversation.voice_on(),
            conversation.speak_replies(),
        );
        let caption = caption_text(conversation.face(), conversation.notice());
        drop(conversation);
        let stage = match &ui.face {
            FaceSource::Ready(stage) => div().size_full().child(stage.clone()).into_any_element(),
            FaceSource::Unasked | FaceSource::Loading { .. } => div().into_any_element(),
            FaceSource::Missing => note("This avatar has no picture on this device yet", palette),
            FaceSource::Failed => note("The avatar could not be loaded", palette),
        };
        let (stop, speaker, mic) = (pane_id.to_owned(), pane_id.to_owned(), pane_id.to_owned());
        Some(
            column()
                .flex_none()
                .child(
                    div()
                        .id(id("avatar-stage", pane_id))
                        .h(px(layout::AVATAR_STAGE_HEIGHT))
                        .w_full()
                        .bg(rgb(palette.canvas))
                        .child(stage)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, _| {
                            this.interrupt_avatar(&stop);
                        })),
                )
                .child(
                    row()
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
                        .when(can_talk, |controls| {
                            controls
                                .child(
                                    toggle(
                                        id("avatar-speak", pane_id),
                                        if aloud { Icon::Volume } else { Icon::VolumeOff },
                                        aloud,
                                        "Read replies aloud",
                                        palette,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.toggle_read_aloud(&speaker, cx);
                                        },
                                    )),
                                )
                                .child(
                                    toggle(
                                        id("avatar-voice", pane_id),
                                        Icon::Mic,
                                        voice_on,
                                        if voice_on {
                                            "End the voice conversation"
                                        } else {
                                            "Talk by voice"
                                        },
                                        palette,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.toggle_avatar_voice(&mic, cx);
                                        },
                                    )),
                                )
                        }),
                )
                .into_any_element(),
        )
    }
}

/// A round button of the strip: lit with the accent while it is on.
fn toggle(
    key: gpui::SharedString,
    glyph: Icon,
    on: bool,
    tip: &'static str,
    palette: &'static Palette,
) -> gpui::Stateful<gpui::Div> {
    row()
        .id(key)
        .flex_none()
        .size(px(composer::CONTROL_HEIGHT))
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .own_press()
        .tooltip(hint(tip, palette))
        .when(on, |button| button.bg(rgb(palette.accent)))
        .when(!on, |button| {
            button.hover(|style| style.bg(rgb(palette.hover)))
        })
        .child(icon(
            glyph,
            desktop::COMPOSER_GLYPH,
            if on { palette.face } else { palette.secondary },
        ))
}

/// A line in the middle of the stage's place.
fn note(text: &'static str, palette: &Palette) -> AnyElement {
    row()
        .size_full()
        .justify_center()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.secondary))
        .child(text)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_names_what_the_avatar_does_and_gives_way_to_why_the_voice_stopped() {
        assert_eq!(caption_text(Face::Idle, None), None);
        assert_eq!(
            caption_text(Face::Listening, None),
            Some(("Listening".to_owned(), false))
        );
        assert_eq!(
            caption_text(Face::Thinking, None),
            Some(("Thinking".to_owned(), false))
        );
        assert_eq!(
            caption_text(Face::Speaking, Some("No microphone")),
            Some(("No microphone".to_owned(), true))
        );
    }
}
