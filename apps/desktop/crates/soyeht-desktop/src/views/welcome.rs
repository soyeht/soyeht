//! What the stage says when the engine has no workspace yet: a workspace is a folder, and the
//! way to start is to ask an agent to make something in a folder or to open one.

use super::{
    cards::Role,
    prelude::*,
    sheet::role_button,
    ui::{folder_refusal_line, question},
};
use crate::{
    shortcuts,
    theme::{Palette, desktop, layout, space, type_scale},
};

impl Workbench {
    pub(super) fn welcome(&self, palette: &'static Palette, cx: &mut Context<Self>) -> AnyElement {
        let start = action(
            palette,
            (
                "welcome-start-agent",
                Icon::Cpu,
                "Start with an agent",
                Role::Primary,
            ),
            cx.listener(|this, _: &ClickEvent, _, cx| this.open_start(cx)),
        );
        let button = match self.folder_refusal() {
            Some(words) => folder_refusal_line(palette, words).into_any_element(),
            None => action(
                palette,
                (
                    "welcome-open-folder",
                    Icon::Folder,
                    "Open a folder",
                    Role::Secondary,
                ),
                cx.listener(|this, _: &ClickEvent, _, cx| this.choose_folder(cx)),
            )
            .into_any_element(),
        };
        question(
            palette,
            "What do you want to make?",
            "Pick a folder, choose an agent and describe it. Or open a folder: a workspace is a folder, and Soyeht opens a terminal in it.",
        )
        .child(row().gap(px(space::X8)).child(start).child(button))
        .child(
            ui_text(FontWeight::MEDIUM, type_scale::SMALL)
                .text_color(rgb(palette.secondary))
                .child(shortcuts::OPEN_FOLDER.label()),
        )
        .when(!self.state.readiness().complete, |stage| {
            stage.child(
                self.readiness_list(palette, cx)
                    .w(px(layout::READINESS_WIDTH)),
            )
        })
        .into_any_element()
    }
}

/// A button of the welcome screen: an icon and what it does; the primary one is ink.
fn action(
    palette: &'static Palette,
    (key, glyph, label, role): (&'static str, Icon, &'static str, Role),
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let ink = if role == Role::Primary {
        palette.face
    } else {
        palette.ink
    };
    // A secondary button sits on the window, where the hairline is the window's own color: it gets
    // the canvas fill that tells it from the window.
    role_button(palette, key.into(), role)
        .when(role == Role::Secondary, |button| {
            button.bg(rgb(palette.canvas))
        })
        .on_click(on_click)
        .child(icon(glyph, desktop::INLINE_GLYPH, ink))
        .child(label)
}
