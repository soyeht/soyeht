//! A pane: the raised card, its header, and the body of its kind. The card is the only raised
//! surface; the header and everything under it are flat.

use super::{
    chip_menu::{header_mode_chip, header_size_chip},
    menus,
    message_flow::{message_chip, message_rim},
    pane_questions::{close_question_strip, on_its_way, question_line},
    race_keep,
    terminal_harness::running_harness,
    ui::{OwnPress, Typeface, column, header_bar, hint, icon, id, pane_card_shell, row, rule},
};
use crate::{
    agent_keys::{pane_strip_keys, workspace_strip_keys, wrap_question_strip},
    assets::Icon,
    open_menu::Menu,
    pane_ui::PaneUi,
    rename::RenameTarget,
    shortcuts,
    terminal_mouse::attach_terminal_mouse,
    terminal_view,
    theme::{Palette, desktop, pane_interior, pane_layout, radius, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, ParentElement,
    SharedString, Styled, div, prelude::FluentBuilder, px, rgb,
};
use gpui::{InteractiveElement, MouseButton, StatefulInteractiveElement};
use soyeht_client::{
    agent::{TICKER_SEPARATOR, elapsed_text, status_word},
    message_flow::Direction,
    pane_header::cwd_label,
    pane_reset,
    safe_defaults::permission_chip,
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
    /// Start the conversation of an avatar pane over.
    NewConversation,
    /// Start the slide show of a presentation.
    Present,
    /// Open an agent beside a document.
    Companion,
    Tasks,
    SplitColumns,
    SplitRows,
    /// The "..." button: the controls that are not one of the header's own.
    More,
    Close,
}

impl Action {
    fn icon(self) -> Icon {
        match self {
            Self::Loop => Icon::Timer,
            Self::NewConversation => Icon::Plus,
            Self::Present => Icon::Play,
            Self::Companion => Icon::Cpu,
            Self::Tasks => Icon::List,
            Self::SplitColumns => Icon::Columns,
            Self::SplitRows => Icon::Rows,
            Self::More => Icon::More,
            Self::Close => Icon::Close,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::NewConversation => "new-conversation",
            Self::Present => "present",
            Self::Companion => "companion",
            Self::Tasks => "tasks",
            Self::SplitColumns => "split-columns",
            Self::SplitRows => "split-rows",
            Self::More => "more",
            Self::Close => "close",
        }
    }

    /// The button's tooltip, named as on the Mac.
    fn title(self) -> &'static str {
        match self {
            Self::Loop => "Loop and lead controls",
            Self::NewConversation => pane_reset::ACTION,
            Self::Present => "Present",
            Self::Companion => "Open an agent beside this document",
            Self::Tasks => "Open workspace tasks",
            Self::SplitColumns => "Split pane into columns",
            Self::SplitRows => "Split pane into rows",
            Self::More => "More",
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

/// The buttons of a pane's header: split, the "..." menu and close.
const HEADER_ACTIONS: [Action; 3] = [Action::SplitColumns, Action::More, Action::Close];

/// What a row of the "..." menu does once the menu is closed.
type MoreAct = Box<dyn Fn(&mut Workbench, &mut Context<Workbench>)>;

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
            .and_then(PaneUi::question)
            .map(|asked| {
                let keys = pane_strip_keys(self, &pane.pane_id, cx);
                question_line(&pane.pane_id, asked, keys, palette, cx)
            });
        let keep_question = race_keep::question(self, &pane.pane_id, cx);
        let received = self
            .state
            .message_flow(&pane.pane_id)
            .is_some_and(|flow| flow.end.direction == Direction::Received);
        let card_id = id("pane", &pane.pane_id);
        let card = pane_card_shell(palette)
            .id(card_id.clone())
            .debug_selector(move || card_id.to_string())
            .relative()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.focus_pane(&pane_id, window, cx)),
            )
            .child(header)
            .child(rule(palette.well, desktop::HAIRLINE))
            .children(question)
            .children(keep_question)
            .child(body)
            .when(received, |card| card.child(message_rim(palette)));
        self.drop_target(card, &pane.pane_id, palette, cx)
            .into_any_element()
    }

    /// The question closing a workspace asks, in a line under the top bar, while the person has
    /// not answered it. A workspace the engine closed meanwhile takes its question with it.
    pub(super) fn workspace_close_question(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.theme.palette();
        let (workspace_id, losing) = self.closing_workspace.clone()?;
        let Some(closing) = self.state.workspace_close_question(&workspace_id, &losing) else {
            self.closing_workspace = None;
            return None;
        };
        let key = format!("workspace-close-{workspace_id}");
        let keys = workspace_strip_keys(self, cx);
        let keyed = [
            (keys.cancel.clone(), "workspace-close-cancel"),
            (keys.confirm.clone(), "workspace-close-confirm"),
        ];
        let strip = close_question_strip(
            &key,
            &closing,
            Some(keyed),
            palette,
            cx,
            |this, close, cx| this.answer_workspace_close(close, cx),
        );
        Some(wrap_question_strip(&key, keys, strip, cx, |this, cx| {
            this.answer_workspace_close(false, cx);
        }))
    }

    /// The header of a terminal, agent or web pane: the state dot and the name, then what the
    /// pane is doing (a terminal's folder, an agent's last action), the agent's state, and the
    /// split, "..." and close buttons.
    pub(super) fn pane_header(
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
            self.state.is_switching(&pane.pane_id),
        );
        let ticker = view
            .map(|view| view.ticker(pane.title.as_deref(), self.pane_folder(&pane.pane_id)))
            .unwrap_or_default();
        let elapsed = view
            .filter(|_| pane.state.is_turn_running())
            .and_then(|view| view.turn.elapsed(Instant::now()))
            .map(elapsed_text);
        let keep = is_agent
            .then(|| race_keep::button(self, pane, cx))
            .flatten();
        let mode_chip = session.and_then(|agent| {
            let option = agent.options.iter().find(|o| o.is_permission_mode());
            permission_chip(option?, agent.operation.as_ref())
        });
        let buttons: Vec<AnyElement> = HEADER_ACTIONS
            .into_iter()
            .map(|action| self.header_button(pane, action, palette, cx))
            .collect();
        let doing = match pane.mode {
            PaneMode::Terminal => folder_line(&pane.cwd, self.machines.in_view_is_local(), palette),
            _ => ticker_line(&pane.pane_id, &ticker, elapsed, palette),
        };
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
            .children(message_chip(
                self.state.message_flow(&pane.pane_id),
                palette,
            ))
            .children(running_harness(pane, palette))
            .child(doing)
            .children(super::move_cards::move_chip(pane, cx, self, palette))
            .children(header_size_chip(palette, pane, self, cx))
            .children(mode_chip.map(|chip| header_mode_chip(self, pane, &chip, palette, cx)))
            .when(is_agent, |header| {
                header.child(
                    div()
                        .min_w_0()
                        .truncate()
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
            .children(keep)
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
                .debug_selector(|| "pane-rename".to_owned())
                .min_w(px(desktop::RENAME_FIELD_MIN_WIDTH))
                .own_press()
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
        // The "..." button opens the list of the other controls, and what a row of it opens (the
        // loop panel) opens under the same button.
        let loop_open = self.menus.is_open(&Menu::Loop(pane.pane_id.clone()));
        let menu = match action {
            Action::Loop => Some(Menu::Loop(pane.pane_id.clone())),
            Action::More if loop_open => Some(Menu::Loop(pane.pane_id.clone())),
            Action::More => Some(Menu::More(pane.pane_id.clone())),
            _ => None,
        };
        let open = menu.as_ref().is_some_and(|menu| self.menus.is_open(menu));
        if matches!(action, Action::Loop | Action::More) && !loop_open {
            // The panel starts again from the pane's loop each time it opens.
            if let Some(ui) = self.panes.get_mut(&pane.pane_id) {
                ui.loop_form = None;
            }
        }
        // What is on its way is asked for once: the button waits for the answer.
        let pending = on_its_way(action, &self.state, &pane.pane_id);
        let connected = self.state.connection == soyeht_client::Connection::Connected && !pending;
        // The slide show is the window's own: it needs slides, not the engine.
        let usable = if action == Action::Present {
            !self.slides_of(&pane.pane_id).is_empty()
        } else {
            connected
        };
        let enabled = menu.is_some() || usable;
        let body = open.then(|| {
            if action == Action::More && !loop_open {
                self.more_list(pane, palette, cx)
            } else {
                self.loop_panel(pane, palette, cx)
            }
        });
        div()
            .relative()
            .flex_none()
            .child(
                row()
                    .id(key.clone())
                    .debug_selector(move || key.to_string())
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
                                Action::Loop | Action::NewConversation | Action::More => {}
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

    /// The rows of the "..." menu: the controls a header leaves out of its own buttons. A row
    /// closes the menu, then does what its action says; one that needs the engine is dimmed and
    /// does nothing while there is no connection, as its button was.
    fn more_list(&mut self, pane: &Pane, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let pane_id = pane.pane_id.clone();
        let connected = self.state.connection == soyeht_client::Connection::Connected;
        // A terminal shows the row too, dimmed, with the reason (contract 26, section 10.2).
        let move_row = matches!(pane.mode, PaneMode::Agent | PaneMode::Terminal)
            .then(|| super::move_cards::move_row(self, cx, palette, pane));
        let mut row = |(action, key, shortcut): (Action, &str, Option<PaneShortcut>),
                       enabled: bool,
                       act: MoreAct| {
            let item = menus::command(
                palette,
                &format!("more-{key}-{pane_id}"),
                action.title(),
                shortcut.map(shortcuts::pane_label).unwrap_or_default(),
                enabled,
            );
            if !enabled {
                return item.into_any_element();
            }
            menus::on_pick(item, cx, move |this, cx| {
                this.close_menu(cx);
                act(this, cx);
            })
        };
        let mut rows = Vec::new();
        rows.extend(move_row);
        if pane.mode == PaneMode::Agent {
            let loop_menu = Menu::Loop(pane.pane_id.clone());
            rows.push(row(
                (Action::Loop, "loop", None),
                true,
                Box::new(move |this, cx| this.toggle_menu(loop_menu.clone(), cx)),
            ));
        }
        let avatar = self.state.avatar_binding_of(pane).is_some();
        if pane_reset::offered(&pane.mode, avatar) {
            let asked = pane.pane_id.clone();
            rows.push(row(
                (Action::NewConversation, "new-conversation", None),
                connected && pane_reset::available(pane),
                Box::new(move |this, cx| this.ask_before_starting_over(&asked, cx)),
            ));
        }
        let split = pane.pane_id.clone();
        rows.push(row(
            (Action::SplitRows, "rows", Some(PaneShortcut::SplitDown)),
            connected && !self.state.split_pending(&pane.pane_id),
            Box::new(move |this, cx| {
                this.split_pane(&split, WorkspacePaneLayoutAxis::Vertical, cx);
            }),
        ));
        rows.push(row(
            (Action::Tasks, "tasks", None),
            connected,
            Box::new(|this, cx| this.open_tasks(cx)),
        ));
        menus::list(rows)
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
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        attach_terminal_mouse(
                            column()
                                .id(super::ui::id("terminal", &pane.pane_id))
                                .debug_selector(|| "terminal-screen".to_owned())
                                .flex_1()
                                .min_h_0()
                                .px(px(terminal_view::SCREEN_SIDE))
                                .pt(px(terminal_view::SCREEN_TOP)),
                            &id,
                            cx,
                        )
                        .when(over_link, |screen| screen.cursor_pointer())
                        .when(!over_link, |screen| screen.cursor_text())
                        .child(terminal_view::surface(
                            cx.entity(),
                            id,
                            palette,
                            focused,
                        )),
                    )
                    .children(super::terminal_messages::strip(
                        &pane.pane_id,
                        palette,
                        self,
                        cx,
                    )),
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

/// A terminal's folder after its name, in mono and cut to the room there is. Only a folder of
/// this computer (`local`) is shortened with its home folder: another machine's home is not known.
fn folder_line(cwd: &str, local: bool, palette: &Palette) -> AnyElement {
    let home = local.then(std::env::home_dir).flatten();
    let label = cwd_label(cwd, home.as_deref().and_then(std::path::Path::to_str));
    let selector = format!("folder-line-{label}");
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(rgb(palette.secondary))
        .mono()
        .text_size(px(type_scale::SMALL))
        .debug_selector(move || selector)
        .child(SharedString::from(label))
        .into_any_element()
}

/// What an agent did last, in one line: a check or a cross in the color of its outcome, the
/// action in mono, and while a turn runs how long it has. The line is cut at the room there is and
/// the tooltip holds everything the ticker says (`ticker`, newest first).
fn ticker_line(
    pane_id: &str,
    ticker: &[String],
    elapsed: Option<String>,
    palette: &'static Palette,
) -> AnyElement {
    let all = ticker.join(TICKER_SEPARATOR);
    let first = ticker.first().map_or("", String::as_str);
    let (mark, said) = match first.chars().next() {
        Some(mark @ ('\u{2713}' | '\u{2715}')) => {
            (Some(mark), first[mark.len_utf8()..].trim_start())
        }
        _ => (None, first),
    };
    row()
        .flex_1()
        .min_w_0()
        .gap(px(space::X6))
        .mono()
        .text_size(px(type_scale::SMALL))
        .children(mark.map(|mark| {
            div()
                .flex_none()
                .text_color(rgb(if mark == '\u{2713}' {
                    palette.success()
                } else {
                    palette.danger()
                }))
                .child(SharedString::from(mark.to_string()))
        }))
        .child(
            // The line is cut at the pane's width: the whole of it is in the tooltip.
            div()
                .id(id("ticker", pane_id))
                .flex_1()
                .min_w_0()
                .truncate()
                .when(!all.is_empty(), |line| {
                    line.tooltip(hint(all.clone(), palette))
                })
                .child(SharedString::from(said.to_owned())),
        )
        // The time gives way after the line does, and ends in an ellipsis: a header too narrow
        // for the name, the status and the buttons never draws one text over another.
        .children(elapsed.map(|elapsed| {
            div()
                .min_w_0()
                .truncate()
                .child(SharedString::from(format!("\u{b7} {elapsed}")))
        }))
        .into_any_element()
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
    dot_color(state.dot(), palette)
}

/// The palette color of the role of a dot.
pub(super) fn dot_color(dot: StateDot, palette: &Palette) -> u32 {
    match dot {
        StateDot::Success => palette.success(),
        StateDot::Accent => palette.accent,
        StateDot::Warning => palette.warning(),
        StateDot::Muted => palette.muted,
        StateDot::Secondary => palette.secondary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_has_split_more_and_close_and_the_loop_is_in_more() {
        assert_eq!(
            HEADER_ACTIONS,
            [Action::SplitColumns, Action::More, Action::Close]
        );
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
        let titles: Vec<_> = HEADER_ACTIONS.iter().map(|action| action.title()).collect();
        assert_eq!(
            titles,
            ["Split pane into columns", "More", "Close this pane"]
        );
        assert_eq!(Action::Loop.title(), "Loop and lead controls");
        assert_eq!(Action::NewConversation.title(), "New conversation");
        assert_eq!(Action::Tasks.title(), "Open workspace tasks");
        assert_eq!(Action::SplitRows.title(), "Split pane into rows");
    }

    #[gpui::test]
    fn dragging_in_a_pane_rename_field_does_not_drag_the_pane(cx: &mut gpui::TestAppContext) {
        use crate::workbench::machines::testing;
        use gpui::{Modifiers, MouseDownEvent, MouseMoveEvent, point};

        let workbench = testing::agent_window(cx);
        let window = testing::draw(cx, &workbench);
        workbench.update_in(window, |this, window, cx| {
            this.begin_rename(RenameTarget::Pane("t".into()), "rename-me", window, cx);
        });
        window.run_until_parked();
        let bounds = window.debug_bounds("pane-rename").unwrap();
        let start = point(bounds.left() + px(4.0), bounds.center().y);
        let end = point(bounds.left() + px(40.0), bounds.center().y);
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_event(MouseMoveEvent {
            position: end,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        assert!(!window.read(|cx| cx.has_active_drag()));
    }
}
