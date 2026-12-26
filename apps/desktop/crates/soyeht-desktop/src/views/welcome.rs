//! What the stage says when the engine has no workspace yet: a workspace is a folder, and the
//! way to start is to ask an agent to make something in a folder or to open one.

use super::{
    cards::Role,
    prelude::*,
    sheet::role_button,
    ui::{empty_state, folder_refusal_line, question},
};
use crate::{
    shortcuts,
    theme::{Palette, desktop, layout, space, type_scale},
};
use soyeht_client::machines::EngineInView;

impl Workbench {
    /// What stands where the panes would be when there is none to draw, in the words of the
    /// computer in view (contract 22, section 7, point 7).
    pub(super) fn nothing_open(
        &self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.machines.engine_in_view(&self.state) {
            EngineInView::MachineAway => super::machines::away_stage(self, palette, cx),
            EngineInView::ThisComputerDown => {
                let hint = super::connection_hint(&self.state.connection)
                    .unwrap_or(super::ENGINE_NOT_RUNNING);
                empty_state(palette, None, hint, None)
                    // Without an engine the report still has the logs, and this is when it is needed.
                    .when(self.state.engine_down(), |stage| {
                        stage.child(self.diagnostics_action(palette, "stage", cx))
                    })
                    .debug_selector(|| "this-computer-down".to_owned())
                    .into_any_element()
            }
            EngineInView::Answers { needs_setup } => self.welcome(palette, needs_setup, cx),
        }
    }

    fn welcome(
        &self,
        palette: &'static Palette,
        needs_setup: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        .when(needs_setup, |stage| {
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
