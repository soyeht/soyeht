//! The readiness checklist: what this machine has of what Soyeht needs, and the command that
//! installs each thing it lacks. Preferences shows it as the Setup panel and the welcome screen
//! shows it while something is missing, as the Mac's `ReadinessChecklistView` does.

use super::{
    preferences::{hairline_button, page},
    switch_popover::well_row,
    ui::{Typeface, chrome_text, column, icon, icon_button, id, row, section, section_label},
    uninstall,
};
use crate::{
    assets::Icon,
    theme::{Palette, desktop, space, type_scale},
    workbench::Workbench,
};
use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, Div, FontWeight, SharedString};
use gpui::{div, prelude::*, px, rgb};
use soyeht_client::{
    Command, Connection,
    machines::EngineInView,
    readiness::{Mark, Row, RowKind},
};

const SUMMARY: &str =
    "What Soyeht needs on this machine, and the command that installs what is missing.";

impl Workbench {
    pub(super) fn setup_page(&mut self, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let local = self.machines.in_view_is_local();
        let away = self.machines.engine_in_view(&self.state) == EngineInView::MachineAway;
        let mut content = if away {
            let name = SharedString::from(self.machines.in_view_name());
            column()
                .gap(px(space::X8))
                .child(chrome_text(FontWeight::BOLD, type_scale::SUBHEADING).child(name))
                .child(super::machines::away_lines(self, palette))
        } else {
            self.readiness_list(palette, cx)
        };
        // Starting at login, the app's updates, the diagnostics and the graphics note are of this
        // computer, whatever machine is in view; keeping the computer awake is what the engine in
        // view says of its own computer.
        if local {
            content = content.child(self.login_start_section(palette, cx));
        }
        content = content.child(super::keep_awake::setup_section(palette, self, cx));
        if local {
            content = content
                .child(self.updates_section(palette, cx))
                .child(self.diagnostics_section(palette, cx))
                .children(uninstall::block(&self.uninstall, cx, palette))
                .children(
                    self.graphics_note
                        .as_deref()
                        .map(|note| section(palette, "Graphics", note.to_owned())),
                );
        }
        page(palette, "Setup", Some(SUMMARY), None, content)
    }

    /// The headline with its "Check again", then the rows: the engine and the tools, then the
    /// agents.
    pub(super) fn readiness_list(&self, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let checklist = self.state.readiness();
        let basics = checklist
            .rows
            .iter()
            .filter(|row| row.kind != RowKind::Harness);
        let agents = checklist
            .rows
            .iter()
            .filter(|row| row.kind == RowKind::Harness);
        let basics: Vec<AnyElement> = basics
            .map(|row| readiness_row(row, checklist.mark(row), palette, cx))
            .collect();
        let agents: Vec<AnyElement> = agents
            .map(|row| readiness_row(row, checklist.mark(row), palette, cx))
            .collect();
        let heading = chrome_text(FontWeight::BOLD, type_scale::SUBHEADING)
            .child(SharedString::from(checklist.headline.clone()));
        let refresh = self.can_recheck_readiness().then(|| {
            hairline_button(
                palette,
                "readiness-refresh".into(),
                Some(Icon::Refresh),
                "Check again",
            )
            .bg(rgb(palette.canvas))
            .on_click(cx.listener(|this, _: &ClickEvent, _, _| {
                this.recheck_readiness();
            }))
        });
        column()
            .gap(px(space::X8))
            .child(row().justify_between().child(heading).children(refresh))
            .child(column().gap(px(space::X4)).children(basics))
            .when(!agents.is_empty(), |list| {
                list.child(
                    div()
                        .pt(px(space::X6))
                        .child(section_label(palette, "AGENTS \u{b7} ONE IS ENOUGH")),
                )
                .child(column().gap(px(space::X4)).children(agents))
            })
    }

    fn can_recheck_readiness(&self) -> bool {
        self.state.connection == Connection::Connected
    }

    fn recheck_readiness(&mut self) {
        if !self.can_recheck_readiness() {
            return;
        }
        self.send(Command::LoadReadiness);
        self.send(Command::LoadHarnesses { rescan: true });
    }
}

fn readiness_row(
    item: &Row,
    mark: Mark,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let (glyph, color) = match mark {
        Mark::Ready => (Icon::Check, palette.success()),
        Mark::Warning => (Icon::Alert, palette.warning()),
        Mark::Neutral => (Icon::Circle, palette.muted),
    };
    let optional = !item.required && item.kind == RowKind::Tool;
    let command = |hint: &String| {
        let copied = hint.clone();
        let tip = "Copy the command";
        let button = icon_button(
            id("readiness-copy", &item.id),
            Icon::Copy,
            palette.secondary,
            tip,
            palette,
        );
        let text = div()
            .mono()
            .truncate()
            .text_size(px(type_scale::CAPTION))
            .text_color(rgb(palette.secondary))
            .child(SharedString::from(hint.clone()));
        let copy = cx.listener(move |_, _: &ClickEvent, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        });
        (text, button.on_click(copy))
    };
    well_row(palette)
        .py(px(space::X6))
        .id(id("readiness-row", &item.id))
        .gap(px(space::X10))
        .child(icon(glyph, desktop::INLINE_GLYPH, color))
        .child(
            column()
                .child(
                    chrome_text(FontWeight::SEMIBOLD, type_scale::CAPTION)
                        .child(SharedString::from(item.title.clone())),
                )
                .when_some(item.note.clone(), |title, note| {
                    title.child(
                        chrome_text(FontWeight::NORMAL, type_scale::MICRO)
                            .text_color(rgb(palette.muted))
                            .child(SharedString::from(note)),
                    )
                }),
        )
        .when(optional, |line| {
            line.child(
                chrome_text(FontWeight::NORMAL, type_scale::MICRO)
                    .text_color(rgb(palette.muted))
                    .child("optional"),
            )
        })
        .child(div().flex_1().min_w_0())
        .when_some(item.hint.as_ref(), |line, hint| {
            let (text, copy) = command(hint);
            line.child(text).child(copy)
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Command, Connection};
    use crate::workbench::machines::testing::agent_window;

    #[gpui::test]
    fn check_again_rescans_harnesses_and_requires_connection(cx: &mut gpui::TestAppContext) {
        agent_window(cx).update(cx, |this, _| {
            this.sent.clear();
            assert!(this.can_recheck_readiness());
            this.recheck_readiness();
            assert!(
                this.sent
                    .iter()
                    .any(|command| matches!(command, Command::LoadReadiness))
            );
            assert!(
                this.sent
                    .iter()
                    .any(|command| matches!(command, Command::LoadHarnesses { rescan: true }))
            );

            this.sent.clear();
            this.state.connection = Connection::Connecting;
            assert!(!this.can_recheck_readiness());
            this.recheck_readiness();
            assert!(this.sent.is_empty());
        });
    }
}
