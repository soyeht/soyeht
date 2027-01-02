//! Rendering of the workbench, laid out as the Mac window is: a top bar of workspace tabs, the
//! rail down the left, and the panes of the selected workspace as neumorphic cards.
//!
//! Only chrome and the pane shell are raised; the inside of a pane is flat. Every color is a
//! role of the active palette and every size is a design token.

mod agent;
mod attachments;
mod avatar;
mod cards;
mod chip_menu;
mod composer;
mod conflict;
mod controls;
mod copy_button;
mod crash_notice;
mod diagnostics;
mod dividers;
mod editor;
mod editor_find;
mod editor_preview;
mod editor_tabs;
mod editor_tree;
pub(crate) mod form_fields;
mod ground;
mod harness_menu;
mod hint;
mod inbox_popover;
mod keep_awake;
#[cfg(test)]
mod layout_tests;
mod login_start;
mod loop_panel;
mod markdown;
mod message_flow;
mod move_cards;
mod move_sheet;
mod pane_questions;
#[cfg(test)]
mod small_card_tests;
pub(crate) use conflict::{ConflictKeys, focus_conflict_choices, keyboard_button};
pub(crate) use markdown::Replies;
pub(crate) use rail::RailPlaces;
mod avatar_face;
mod avatar_settings;
mod avatar_voice_sections;
mod folder_picker;
mod machine_sheet;
mod machines;
pub(crate) mod menus;
mod option_row;
pub(crate) mod overlay;
mod pairing;
mod pane;
mod pane_drag;
mod permission;
mod places;
mod preferences;
mod prefs_harnesses;
mod prefs_privacy;
mod prefs_skills;
mod prefs_usage;
mod prefs_voice;
mod prefs_voice_cloud;
mod prefs_voice_runtime;
mod prelude;
mod presentation;
mod quit_question;
mod race_keep;
mod race_popover;
mod rail;
mod readiness;
mod resize_handles;
pub(crate) mod selectable;
mod settings;
mod sheet;
mod slash;
mod start;
pub(crate) use start::StartKeys;
mod switch_popover;
mod tasks;
mod terminal_harness;
mod terminal_menu;
mod terminal_messages;
mod theme_swatch;
mod tiles;
mod trust_prompt;
pub(crate) use trust_prompt::TrustKeys;
mod uninstall;
pub(crate) use uninstall::{Act as UninstallAct, UninstallKeys};
mod web;

pub(crate) use tiles::sizing;
pub(crate) use ui::is_turn_down;

mod top_bar;
pub(crate) use top_bar::notify_after_draw;
mod top_bar_popup;
mod ui;
mod updates;
mod usage_ring;
mod welcome;
mod wheel;
mod window_controls;
mod writing;

use crate::{
    assets::Icon,
    avatar_settings_ui::{self, OpenAvatarSettings},
    stage::Room,
    terminal_view::CellSize,
    theme::{desktop, fonts, glyph, pane_layout, space, type_scale},
    workbench::{ToggleInbox, Workbench},
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, relative, rgb,
};
use soyeht_client::Connection;
use soyeht_protocol::client_policy::ENGINE_CONNECTING;

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.stage.settle_zoom(
            self.arrangement_editable(),
            self.state
                .selected_workspace()
                .map(|workspace| workspace.workspace_id.as_str()),
        );
        self.hold_sheet_keys(window, cx);
        crate::inbox_flow::settle(self, window, cx);
        conflict::settle_conflict_keys(self, window, cx);
        self.apply_focus_request(window, cx);
        let on_stage = self.set_stage();
        self.settle_preedit(window, cx);
        self.settle_rename(window, cx);
        self.window.height = f32::from(window.viewport_size().height);
        self.window.width = f32::from(window.viewport_size().width);
        self.web_shown.clear();
        self.approvals.begin_frame();
        crate::avatar_actions::settle_avatars(self, cx);
        menus::window_measured(self.window.height, cx);
        overlay::begin_frame(cx);
        let palette = self.theme.palette();
        let root = div()
            .id("workbench")
            .key_context("Workbench")
            .track_focus(&self.focus)
            // Escape cancels the drag of a pane before the pane in front takes the key.
            .capture_key_down(cx.listener(Self::pane_drag_key))
            .capture_key_down(cx.listener(|this, _, _, _| this.approvals.forget_key_press()))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_down(cx.listener(Self::tasks_key))
            .on_mouse_up(MouseButton::Left, pane_drag::ended(cx))
            .on_mouse_up_out(MouseButton::Left, pane_drag::ended(cx))
            .when(
                self.state.selected_workspace().is_some() && !self.sheet_is_modal(),
                |root| root.on_action(cx.listener(Self::new_terminal)),
            )
            .on_action(cx.listener(Self::open_folder_action))
            .on_action(cx.listener(|this, _: &ToggleInbox, _, cx| {
                crate::inbox_flow::toggle(this, cx);
            }))
            .on_action(
                cx.listener(|this, action: &OpenAvatarSettings, window, cx| {
                    avatar_settings_ui::open_action(this, action, window, cx);
                }),
            )
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(Self::create_task_key))
            .on_action(cx.listener(Self::create_and_dispatch_task_key));
        let root = crate::workbench::pane_key_handlers(
            root,
            self.pane_keys_enabled(),
            self.new_pane_enabled(),
            self.workspace_keys_enabled(),
            cx,
        );
        let uninstall_keys = self.uninstall_keys(cx);
        let screen = root
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.window))
            .text_color(rgb(palette.ink))
            .font_family(fonts::UI)
            .line_height(relative(desktop::LINE_HEIGHT_UI))
            .text_size(px(type_scale::CAPTION))
            // The Mac's top inset: the bar floats this far under the window's edge.
            .pt(px(space::X8))
            .child(self.top_bar(palette, window, cx))
            .children(self.notice_strip(palette, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    // The open rail starts in the screen padding, and the first pane follows it
                    // after the grid's padding (Tela 12); without the rail the panes keep the
                    // whole margin.
                    .when(self.rail_open, |row| {
                        row.pl(px(pane_layout::SCREEN_PADDING))
                    })
                    .children(self.rail_open.then(|| self.rail(palette, cx)))
                    .child(self.stage(on_stage, palette, cx)),
            )
            .children(
                self.prefs_open()
                    .then(|| self.preferences_overlay(palette, window.viewport_size(), cx)),
            )
            .children(folder_picker::sheet(self, cx))
            .children(self.trust_prompt_sheet(cx))
            .children(move_sheet::move_sheet(self, cx, palette))
            .children(uninstall::question(
                palette,
                cx,
                &self.uninstall,
                soyeht_client::uninstall::open_sessions(self.state.panes()),
                (self.window.width, self.window.height),
                &uninstall_keys,
                crate::uninstall_ui::act,
            ))
            .children(pairing::pairing_sheet(self, cx, palette))
            .children(machine_sheet::machine_sheet(self, cx))
            .children(avatar_settings::sheet(self, palette, cx))
            .children(quit_question::quit_question(self, cx))
            .children(resize_handles::handles(window))
            .child(crate::workbench::input_surface(&self.focus, cx));
        // A page that is a window of its own stays where it was until it is told to go.
        self.hide_unshown_web();
        self.approvals.end_frame();
        screen
    }
}

impl Workbench {
    /// The one line under the top bar, when something asks for it. One at a time, whatever is
    /// waiting: rows stacked under the bar would take the panes' room and crowd the bar, so the
    /// others wait for the one in front to be answered. A question the person asked for (closing
    /// a workspace) comes first, then a failure, then what the window asks on its own (the crash
    /// report, starting at login).
    fn notice_strip(
        &mut self,
        palette: &'static crate::theme::Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.workspace_close_question(cx)
            .or_else(|| self.problem_line(cx, palette))
            .or_else(|| move_cards::unfinished_banner(palette, self, cx))
            .or_else(|| {
                self.crash_notice_row(palette, cx)
                    .map(IntoElement::into_any_element)
            })
            .or_else(|| self.login_start_question(cx))
    }

    /// The failure of a request, until the person dismisses it.
    fn problem_line(
        &mut self,
        cx: &mut Context<Self>,
        palette: &'static crate::theme::Palette,
    ) -> Option<AnyElement> {
        let text = self.state.problem()?.to_owned();
        let repair = self.repair_button(palette, cx);
        Some(
            ui::notice_row()
                .id("problem")
                // The close glyph stays at the first line when the text wraps to several.
                .items_start()
                .text_size(px(type_scale::CONTROL))
                .text_color(rgb(palette.warning()))
                .cursor_pointer()
                .tooltip(ui::hint("Dismiss", palette))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.state.dismiss_problem();
                    cx.notify();
                }))
                // The whole text, wrapped: a line cut at the window's width loses its end.
                .child(div().flex_1().min_w_0().child(SharedString::from(text)))
                .children(repair)
                .child(ui::icon(Icon::Close, glyph::TAB_CLOSE, palette.warning()))
                .into_any_element(),
        )
    }

    /// The panes of the selected workspace, tiled as its layout says. The outermost panes keep
    /// the margin the design gives them from the window and the top bar (24); beside the open
    /// rail the first one follows it after the grid's padding.
    fn stage(
        &mut self,
        on_stage: tiles::OnStage,
        palette: &'static crate::theme::Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let outer = pane_layout::SCREEN_PADDING + pane_layout::GRID_PADDING;
        let left = if self.rail_open {
            pane_layout::GRID_PADDING
        } else {
            outer
        };
        // What the panes have is measured whatever the stage shows: a new terminal starts at it.
        let workbench = cx.entity();
        let room = gpui::canvas(
            move |bounds, _, cx| {
                let size = (
                    f64::from(f32::from(bounds.size.width)),
                    f64::from(f32::from(bounds.size.height)),
                );
                let cell = CellSize::measure(cx);
                workbench.update(cx, |this, _| this.stage.room = Some(Room { size, cell }));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top(px(outer))
        .bottom(px(outer))
        .right(px(outer))
        .left(px(left));
        let stage = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .pt(px(outer))
            .pb(px(outer))
            .pr(px(outer))
            .pl(px(left));
        // The room is placed in the stage, over the same area as the panes.
        stage
            .relative()
            .child(room)
            .child(self.tiles(on_stage, palette, cx))
    }
}

/// Picks the singular or plural wording for `count`.
pub(super) fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// What the stage says when the connection is not up, and so there is nothing else to show. A
/// live connection with no workspace shows the welcome instead.
pub(crate) fn connection_hint(connection: &Connection) -> Option<&'static str> {
    match connection {
        Connection::Connecting => Some(ENGINE_CONNECTING),
        Connection::Starting => Some("Starting the engine\u{2026}"),
        Connection::Connected => None,
        Connection::Disconnected(_) => Some(ENGINE_NOT_RUNNING),
    }
}

/// This computer's engine does not answer, for no reason that is known.
const ENGINE_NOT_RUNNING: &str = "The engine is not running. Start it and this window reconnects.";
