//! A pane: the raised card, its header, and the body of its kind. The card is the only raised
//! surface; the header and everything under it are flat.

use super::{
    cards::{Role, button},
    editor::strip,
    ui::{
        OwnPress, Typeface, chrome_text, column, grow, header_bar, hint, icon, id, pane_card_shell,
        pressable, row, rule, toggles_menu,
    },
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    rename::RenameTarget,
    shortcuts, terminal_view,
    theme::{Palette, desktop, pane_interior, pane_layout, radius, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, ParentElement,
    SharedString, Styled, div, prelude::FluentBuilder, px, rgb,
};
use gpui::{
    InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent, StatefulInteractiveElement,
};
use soyeht_client::{
    agent::{elapsed_text, status_word},
    pane_close::Closing,
    safe_defaults::{PermissionChip, permission_chip},
    terminal_state::{self, Severity},
};
use soyeht_protocol::{
    Pane, PaneMode, PaneState, WorkspacePaneLayoutAxis,
    client_policy::{PaneShortcut, StateDot},
};
use std::time::Instant;

/// The buttons of the header, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Loop,
    /// Start the slide show of a presentation.
    Present,
    /// Open an agent beside a document.
    Companion,
    Tasks,
    SplitColumns,
    SplitRows,
    Close,
}

impl Action {
    fn icon(self) -> Icon {
        match self {
            Self::Loop => Icon::Timer,
            Self::Present => Icon::Play,
            Self::Companion => Icon::Cpu,
            Self::Tasks => Icon::List,
            Self::SplitColumns => Icon::Columns,
            Self::SplitRows => Icon::Rows,
            Self::Close => Icon::Close,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::Present => "present",
            Self::Companion => "companion",
            Self::Tasks => "tasks",
            Self::SplitColumns => "split-columns",
            Self::SplitRows => "split-rows",
            Self::Close => "close",
        }
    }

    /// The button's tooltip, named as on the Mac.
    fn title(self) -> &'static str {
        match self {
            Self::Loop => "Loop and lead controls",
            Self::Present => "Present",
            Self::Companion => "Open an agent beside this document",
            Self::Tasks => "Open workspace tasks",
            Self::SplitColumns => "Split pane into columns",
            Self::SplitRows => "Split pane into rows",
            Self::Close => "Close this pane",
        }
    }
}

impl Action {
    /// The tooltip: the title, and the key that does the same where there is one.
    fn tooltip(self) -> String {
        let key = match self {
            Self::SplitColumns => PaneShortcut::SplitRight,
            Self::SplitRows => PaneShortcut::SplitDown,
            Self::Close => PaneShortcut::ClosePane,
            _ => return self.title().to_owned(),
        };
        shortcuts::with_key(self.title(), key)
    }
}

fn actions(mode: &PaneMode) -> Vec<Action> {
    let mut all = Vec::new();
    if *mode == PaneMode::Agent {
        all.push(Action::Loop);
    }
    all.extend([
        Action::Tasks,
        Action::SplitColumns,
        Action::SplitRows,
        Action::Close,
    ]);
    all
}

impl Workbench {
    pub(super) fn pane_card(
        &mut self,
        pane: &Pane,
        focused: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane.pane_id.clone();
        // An editor has a header of its own: the file's path, not the pane's name and state.
        let (header, body) = match pane.mode {
            PaneMode::Editor => (
                self.editor_header(cx, pane, palette),
                self.editor_body(cx, palette, pane, focused),
            ),
            PaneMode::Terminal => (
                self.pane_header(pane, palette, cx),
                self.terminal_body(pane, focused, palette, cx),
            ),
            PaneMode::Agent => (
                self.pane_header(pane, palette, cx),
                self.agent_body(pane, palette, cx),
            ),
            PaneMode::Web => (
                self.pane_header(pane, palette, cx),
                self.web_body(&pane.pane_id, palette, cx),
            ),
            PaneMode::Writing if pane.writing_kind.is_some() => (
                self.writing_header(palette, pane, cx),
                self.writing_body(cx, pane),
            ),
            _ => (
                self.pane_header(pane, palette, cx),
                notice_body(palette, &mode_notice(pane)),
            ),
        };
        let header = self.draggable_header(header, pane, palette);
        let question = self
            .panes
            .get(&pane.pane_id)
            .and_then(|ui| ui.closing.clone())
            .map(|closing| self.close_question(&pane.pane_id, &closing, palette, cx));
        let card = pane_card_shell(palette)
            .id(id("pane", &pane.pane_id))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.focus_pane(&pane_id, window, cx)),
            )
            .child(header)
            .child(rule(palette.well, desktop::HAIRLINE))
            .children(question)
            .child(body);
        self.drop_target(card, &pane.pane_id, palette, cx)
            .into_any_element()
    }

    /// The question closing a pane asks, in a line under its header: the Mac's alert, with the
    /// same words, and Cancel and the close word for answers.
    fn close_question(
        &mut self,
        pane_id: &str,
        closing: &Closing,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = pane_id.to_owned();
        close_question_strip(pane_id, closing, palette, cx, move |this, close, cx| {
            this.answer_close(&owner, close, cx);
        })
    }

    /// The question closing a workspace asks, in a line under the top bar, while the person has
    /// not answered it. A workspace the engine closed meanwhile takes its question with it.
    pub(super) fn workspace_close_question(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.theme.palette();
        let workspace_id = self.closing_workspace.clone()?;
        let Some(closing) = self.workspace_question(&workspace_id) else {
            self.closing_workspace = None;
            return None;
        };
        Some(close_question_strip(
            &format!("workspace-close-{workspace_id}"),
            &closing,
            palette,
            cx,
            |this, close, cx| this.answer_workspace_close(close, cx),
        ))
    }

    fn pane_header(
        &mut self,
        pane: &Pane,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_agent = pane.mode == PaneMode::Agent;
        let view = self.state.agent(&pane.pane_id);
        let needs_you = pane.state == PaneState::WaitingForYou
            || view.is_some_and(|view| view.permission.is_some());
        let session = pane.agent.as_ref();
        let status = status_word(
            &pane.state,
            session.is_some_and(|agent| !agent.auth_methods.is_empty()),
            session.is_some_and(|agent| agent.session_id.is_some()),
        );
        let ticker = view.and_then(|view| view.ticker(pane.title.as_deref()));
        let elapsed = view
            .filter(|_| pane.state.is_turn_running())
            .and_then(|view| view.turn.elapsed(Instant::now()))
            .map(elapsed_text);
        let mode_chip = session.and_then(|agent| {
            let option = agent
                .options
                .iter()
                .find(|option| option.is_permission_mode());
            permission_chip(option?, agent.operation.as_ref())
        });
        let buttons: Vec<AnyElement> = actions(&pane.mode)
            .into_iter()
            .map(|action| self.header_button(pane, action, palette, cx))
            .collect();
        header_bar(pane_layout::HEADER_HEIGHT)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(type_scale::CONTROL))
            .text_color(rgb(palette.secondary))
            .child(
                div()
                    .size(px(pane_layout::HEADER_STATE_DOT))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(state_color(&pane.state, palette))),
            )
            .child(self.pane_title(palette, cx, pane))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::X4))
                    .pr(px(space::X12))
                    .child(
                        // The line is cut at the pane's width: the whole of it is in the tooltip.
                        div()
                            .id(id("ticker", &pane.pane_id))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(ticker.is_some(), |line| {
                                line.tooltip(hint(ticker.clone().unwrap_or_default(), palette))
                            })
                            .child(SharedString::from(ticker.unwrap_or_default())),
                    )
                    .children(elapsed.map(|elapsed| {
                        div()
                            .flex_none()
                            .mono()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(type_scale::SMALL))
                            .child(format!("\u{b7} {elapsed}"))
                    })),
            )
            .children(mode_chip.map(|chip| self.header_mode_chip(pane, &chip, palette, cx)))
            .when(is_agent, |header| {
                header.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(type_scale::SMALL))
                        .text_color(rgb(if needs_you {
                            palette.accent
                        } else {
                            palette.secondary
                        }))
                        .child(SharedString::from(status)),
                )
            })
            .children(buttons)
    }

    /// The pane's name, which a double click turns into a field to rename it in. The title gives
    /// way first, so the header buttons always fit a narrow pane.
    fn pane_title(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
        pane: &Pane,
    ) -> AnyElement {
        let target = RenameTarget::Pane(pane.pane_id.clone());
        let title = div()
            .min_w_0()
            .max_w(px(desktop::PANE_TITLE_MAX_WIDTH))
            .font_weight(FontWeight::EXTRA_BOLD)
            .text_size(px(type_scale::BODY))
            .text_color(rgb(palette.ink));
        if let Some(field) = self.rename_field(&target) {
            field.update(cx, |field, _| field.style(palette, "Name"));
            return title
                .min_w(px(desktop::RENAME_FIELD_MIN_WIDTH))
                .child(field)
                .into_any_element();
        }
        let name = pane.name.clone();
        title
            .id(id("pane-title", &pane.pane_id))
            .truncate()
            .tooltip(hint("Double-click to rename", palette))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() >= 2 {
                    this.begin_rename(target.clone(), &name, window, cx);
                }
            }))
            .child(SharedString::from(pane.name.clone()))
            .into_any_element()
    }

    /// The permission mode of an agent pane, in the header: the harness's own name for it, in the
    /// warning role while it approves every action without asking. A click opens the same menu of
    /// modes as the composer's chip, under the chip (contract 25).
    fn header_mode_chip(
        &mut self,
        pane: &Pane,
        chip: &PermissionChip,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu = Menu::PaneMode {
            pane_id: pane.pane_id.clone(),
            config_id: chip.config_id.clone(),
        };
        let open = self.menus.is_open(&menu);
        let choices: Vec<(String, String, bool)> = chip
            .modes
            .iter()
            .map(|mode| (mode.value.clone(), mode.name.clone(), mode.full_access))
            .collect();
        let rows = open.then(|| {
            super::composer::config_rows(
                &pane.pane_id,
                &chip.config_id,
                &choices,
                chip.current.as_deref(),
                palette,
                cx,
            )
        });
        let tone = if chip.full_access {
            palette.warning()
        } else {
            palette.secondary
        };
        let enabled = self.config_enabled(pane);
        let frame = row()
            .id(id("pane-mode", &pane.pane_id))
            .tooltip(hint(chip.help.clone(), palette))
            .flex_none()
            .max_w(px(pane_layout::HEADER_MODE_CHIP_WIDTH))
            .h(px(pane_layout::HEADER_HEIGHT))
            .gap(px(space::X4))
            .px(px(space::X6))
            .rounded(px(radius::COMPACT));
        let button = toggles_menu(frame, enabled, palette, menu, cx)
            .child(icon(
                if chip.full_access {
                    Icon::ShieldAlert
                } else {
                    Icon::Shield
                },
                desktop::HEADER_ACTION_GLYPH,
                tone,
            ))
            .child(
                chrome_text(FontWeight::SEMIBOLD, type_scale::SMALL)
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(tone))
                    .when(chip.applying, |text| {
                        text.opacity(pane_interior::DISABLED_OPACITY)
                    })
                    .child(SharedString::from(chip.title.clone())),
            );
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(rows.map(|rows| {
                super::menus::popup(
                    palette,
                    Anchor::TopLeft,
                    (0.0, pane_layout::HEADER_HEIGHT + space::X4),
                    super::menus::list(rows),
                    cx,
                )
            }))
            .into_any_element()
    }

    /// A button of a pane's header; a header of its own kind (an editor's) draws the ones it shares.
    pub(super) fn header_button(
        &mut self,
        pane: &Pane,
        action: Action,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane.pane_id.clone();
        let key = id(action.name(), &pane.pane_id);
        // The loop button opens the loop panel.
        let menu = (action == Action::Loop).then(|| Menu::Loop(pane.pane_id.clone()));
        let open = menu.as_ref().is_some_and(|menu| self.menus.is_open(menu));
        if action == Action::Loop && !open {
            // The panel starts again from the pane's loop each time it opens.
            if let Some(ui) = self.panes.get_mut(&pane.pane_id) {
                ui.loop_form = None;
            }
        }
        // A companion is asked for once: the button waits for the agent to open.
        let pending = action == Action::Companion && self.state.companion_pending(&pane.pane_id);
        let connected = self.state.connection == soyeht_client::Connection::Connected && !pending;
        // The slide show is the window's own: it needs slides, not the engine.
        let usable = if action == Action::Present {
            !self.slides_of(&pane.pane_id).is_empty()
        } else {
            connected
        };
        let enabled = menu.is_some() || usable;
        let body = open.then(|| self.loop_panel(pane, palette, cx));
        div()
            .relative()
            .flex_none()
            .child(
                row()
                    .id(key)
                    .w(px(pane_layout::HEADER_ACTION_WIDTH))
                    .h(px(pane_layout::HEADER_HEIGHT))
                    .justify_center()
                    .rounded(px(radius::COMPACT))
                    .when(!enabled, |button| {
                        button.opacity(pane_interior::DISABLED_OPACITY)
                    })
                    .when(enabled, |button| {
                        button
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.hover)))
                    })
                    .own_press()
                    .tooltip(hint(action.tooltip(), palette))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(menu) = menu.clone() {
                            this.toggle_menu(menu, cx);
                        } else if enabled {
                            match action {
                                Action::SplitColumns => this.split_pane(
                                    &pane_id,
                                    WorkspacePaneLayoutAxis::Horizontal,
                                    cx,
                                ),
                                Action::SplitRows => {
                                    this.split_pane(&pane_id, WorkspacePaneLayoutAxis::Vertical, cx)
                                }
                                Action::Close => this.request_close_pane(&pane_id, cx),
                                Action::Present => this.present(&pane_id, cx),
                                Action::Companion => this.open_companion(&pane_id, cx),
                                Action::Tasks => this.open_tasks(cx),
                                Action::Loop => {}
                            }
                        }
                    }))
                    .child(icon(
                        action.icon(),
                        desktop::HEADER_ACTION_GLYPH,
                        palette.secondary,
                    )),
            )
            .children(body.map(|body| {
                super::menus::popup(
                    palette,
                    Anchor::TopRight,
                    (
                        pane_layout::HEADER_ACTION_WIDTH,
                        pane_layout::HEADER_HEIGHT + space::X4,
                    ),
                    body,
                    cx,
                )
            }))
            .into_any_element()
    }

    /// A terminal: the notice its state calls for above the screen, the screen, and under it the
    /// notice for output that was not recorded.
    fn terminal_body(
        &self,
        pane: &Pane,
        focused: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = pane.pane_id.clone();
        let over_link = self
            .panes
            .get(&id)
            .is_some_and(|ui| ui.terminal.hover.is_some());
        let menu = self.terminal_menu((&id, palette), cx);
        let gap = self
            .state
            .has_gap(&pane.pane_id)
            .then_some(terminal_state::RECORDED_GAP);
        column()
            .flex_1()
            .min_h_0()
            .children(
                terminal_state::notice(&pane.state, pane.exit_code)
                    .map(|notice| banner(notice, palette)),
            )
            .child(
                column()
                    .id(super::ui::id("terminal", &pane.pane_id))
                    .flex_1()
                    .min_h_0()
                    .px(px(space::X2))
                    .pt(px(space::X8))
                    .on_scroll_wheel(cx.listener({
                        let id = id.clone();
                        move |this, event, _, cx| this.scroll_terminal(&id, event, cx)
                    }))
                    // Select with the primary button, open an address with the link key held,
                    // and the menu on the secondary one.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let id = id.clone();
                            move |this, event, _, cx| this.terminal_mouse_down(&id, event, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener({
                            let id = id.clone();
                            move |this, event: &MouseDownEvent, _, cx| {
                                this.terminal_context_menu(&id, event.position, cx)
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener({
                        let id = id.clone();
                        move |this, event: &MouseMoveEvent, _, cx| {
                            this.terminal_hover(&id, (event.position, &event.modifiers), cx)
                        }
                    }))
                    .when(over_link, |screen| screen.cursor_pointer())
                    .when(!over_link, |screen| screen.cursor_text())
                    .child(terminal_view::surface(cx.entity(), id, palette, focused)),
            )
            .children(menu)
            .children(gap.map(|notice| {
                div()
                    .flex_none()
                    .p(px(space::X10))
                    .child(notice_label(notice, palette))
            }))
            .into_any_element()
    }
}

/// The line above a terminal's screen: on the pane's face when it only informs, on a well when
/// something is wrong.
fn banner(notice: terminal_state::Notice, palette: &Palette) -> AnyElement {
    row()
        .flex_none()
        .px(px(space::X10))
        .py(px(space::X7))
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(type_scale::CONTROL))
        .when(notice.severity == Severity::Warning, |line| {
            line.bg(rgb(palette.well))
        })
        .child(notice_label(notice, palette))
        .into_any_element()
}

/// A notice's icon and words, in the secondary ink or the warning color.
fn notice_label(notice: terminal_state::Notice, palette: &Palette) -> Div {
    let (glyph, color) = match notice.severity {
        Severity::Neutral => (Icon::Stopped, palette.secondary),
        Severity::Warning => (Icon::Alert, palette.warning()),
    };
    super::agent::labelled(glyph, color, notice.text)
}

pub(super) fn notice_body(palette: &Palette, message: &str) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .px(px(space::X18))
        .text_color(rgb(palette.muted))
        // The sentence wraps inside the card, whatever its width.
        .child(
            div()
                .min_w_0()
                .text_center()
                .child(SharedString::from(message.to_owned())),
        )
        .into_any_element()
}

fn mode_notice(pane: &Pane) -> String {
    match (&pane.mode, &pane.writing_kind) {
        (PaneMode::Writing, _) => super::ui::not_available("This document"),
        (PaneMode::Terminal | PaneMode::Agent | PaneMode::Editor | PaneMode::Web, _) => {
            String::new()
        }
    }
}

/// The color of the state dot: the palette role the contract gives the state (`x-clientPolicy`,
/// `paneStates`, which the Mac's pane header resolves too).
fn state_color(state: &PaneState, palette: &Palette) -> u32 {
    match state.dot() {
        StateDot::Success => palette.success(),
        StateDot::Accent => palette.accent,
        StateDot::Warning => palette.warning(),
        StateDot::Muted => palette.muted,
        StateDot::Secondary => palette.secondary,
    }
}

/// The line that asks `closing` and takes Cancel or the close word for an answer; `answer`
/// gets whether to close. `key` tells its buttons from those of other questions on the screen.
pub(super) fn close_question_strip(
    key: &str,
    closing: &Closing,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    answer: impl Fn(&mut Workbench, bool, &mut Context<Workbench>) + Clone + 'static,
) -> AnyElement {
    let Closing::Confirm {
        title,
        message,
        confirm_title,
    } = closing
    else {
        return div().into_any_element();
    };
    let mut answers = Vec::new();
    for (close, role, text) in [
        (false, Role::Secondary, "Cancel"),
        (true, Role::Destructive, confirm_title.as_str()),
    ] {
        let answer = answer.clone();
        answers.push(pressable(
            button(id(text, key), role, text, palette),
            true,
            cx,
            move |this, cx| answer(this, close, cx),
        ));
    }
    strip(palette)
        .child(grow().child(SharedString::from(format!("{title} {message}"))))
        .children(answers)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_have_the_loop_button_and_terminals_do_not() {
        assert_eq!(actions(&PaneMode::Agent)[0], Action::Loop);
        assert_eq!(actions(&PaneMode::Terminal)[0], Action::Tasks);
        assert_eq!(actions(&PaneMode::Agent).len(), 5);
        assert_eq!(*actions(&PaneMode::Terminal).last().unwrap(), Action::Close);
    }

    #[test]
    fn the_state_dot_follows_the_macs_colors() {
        let palette = crate::theme::ThemeName::NeoMilk.palette();
        assert_eq!(state_color(&PaneState::Working, palette), palette.success());
        assert_eq!(state_color(&PaneState::Idle, palette), palette.success());
        assert_eq!(
            state_color(&PaneState::WaitingForYou, palette),
            palette.accent
        );
        assert_eq!(
            state_color(&PaneState::NoSignal, palette),
            palette.warning()
        );
        assert_eq!(state_color(&PaneState::Dead, palette), palette.muted);
        assert_eq!(
            state_color(&PaneState::Cancelling, palette),
            palette.secondary
        );
    }

    #[test]
    fn the_header_buttons_are_named_as_the_mac_names_them() {
        let titles: Vec<_> = actions(&PaneMode::Agent)
            .iter()
            .map(|action| action.title())
            .collect();
        assert_eq!(
            titles,
            [
                "Loop and lead controls",
                "Open workspace tasks",
                "Split pane into columns",
                "Split pane into rows",
                "Close this pane"
            ]
        );
    }
}
