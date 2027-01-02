//! Preferences, from the rail's gear: a floating sheet over the window with the panels down the
//! left, on the canvas, and the open one beside them on the face. Nothing on a page is raised or
//! inset: rows have a hairline between them and buttons are ink or hairline.

use super::sheet;
use super::ui::{
    OwnPress, Typeface, UiSemibold, caption, close_button, column, focus_ring, hairline_box, icon,
    id, row, tab_stop,
};
use crate::{
    assets::Icon,
    build_info,
    neo::{self, Float},
    prefs::{Section, page_width, sheet_extent},
    theme::{
        Palette, control, desktop, preferences, radius, sheet as sheet_tokens, space, type_scale,
    },
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, MouseButton, Pixels, SharedString, Size, div,
    prelude::*, px, rgb,
};
use soyeht_client::Connection;

impl Workbench {
    /// The Preferences panel over the whole window, `window` points big.
    pub(super) fn preferences_overlay(
        &mut self,
        palette: &'static Palette,
        window: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (width, height) = sheet_extent((f32::from(window.width), f32::from(window.height)));
        self.prefs.detail_width = page_width(width);
        let section = self.prefs.section();
        let detail = match section {
            Section::Setup => self.setup_page(palette, cx),
            Section::Appearance => self.appearance_page(palette, cx),
            Section::Harnesses => self.harnesses_page(palette, cx),
            Section::Usage => self.usage_page(palette, cx),
            Section::Skills => self.skills_page(palette, cx),
            Section::Voice => super::prefs_voice::voice_page(self, palette, cx),
            Section::Privacy => super::prefs_privacy::privacy_page(palette),
        };
        let sidebar = self.sidebar(section, palette, cx);
        let sheet_focus = self.prefs.sheet_focus(cx);
        sheet::centered_layer(palette)
            .child(
                neo::floating(palette, Float::Sheet, radius::PANEL)
                    .id("preferences")
                    .track_focus(&sheet_focus)
                    .relative()
                    .w(px(width))
                    .h(px(height))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .ui()
                    .text_color(rgb(palette.ink))
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_menu(cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(sidebar)
                    .child(detail)
                    .child(
                        // At the right of the title's line, where a sheet's header has it.
                        tab_stop(close_button("preferences-close", palette), true, palette)
                            .debug_selector(|| "preferences-close".to_owned())
                            .absolute()
                            .top(px(
                                space::X16 + (control::HEIGHT - sheet_tokens::CLOSE_SIZE) / 2.0
                            ))
                            .right(px(desktop::PREFERENCES_SIDE_PADDING))
                            .on_click(cx.listener(|this, _, _, cx| this.close_menu(cx))),
                    ),
            )
            .into_any_element()
    }

    /// The panels down the left, and the build and the engine at the foot.
    fn sidebar(
        &mut self,
        selected: Section,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let handles = self.prefs.section_handles(cx);
        let items: Vec<AnyElement> = Section::ALL
            .into_iter()
            .zip(handles)
            .map(|(section, handle)| {
                let current = section == selected;
                row()
                    .id(id("preferences-section", section.title()))
                    .h(px(desktop::PREFERENCES_SIDEBAR_ROW_HEIGHT))
                    .gap(px(space::X10))
                    .px(px(space::X10))
                    .rounded(px(control::RADIUS))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .track_focus(&handle)
                    .focus(|style| style.border_color(rgb(palette.accent)))
                    .cursor_pointer()
                    .when(current, |item| item.bg(rgb(palette.hover)))
                    .when(!current, |item| {
                        item.hover(|style| style.bg(rgb(palette.hover)))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_section(section, cx)
                    }))
                    .child(icon(
                        section_icon(section),
                        desktop::PREFERENCES_GLYPH,
                        palette.secondary,
                    ))
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .chosen_weight(current)
                            .text_color(rgb(palette.ink))
                            .child(section.title()),
                    )
                    .into_any_element()
            })
            .collect();
        let engine = if self.state.connection == Connection::Connected {
            "Engine connected"
        } else {
            super::machines::waiting_words(self).unwrap_or("Engine reconnecting")
        };
        column()
            .w(px(preferences::SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .bg(rgb(palette.canvas))
            .border_r_1()
            .border_color(rgb(palette.well))
            .py(px(space::X16))
            .px(px(space::X12))
            .gap(px(space::X2))
            .child(
                div()
                    .px(px(space::X10))
                    .pb(px(space::X8))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(type_scale::CAPTION))
                    .text_color(rgb(palette.secondary))
                    .child("Preferences"),
            )
            .children(items)
            .child(div().flex_1())
            .child(
                column()
                    .px(px(space::X12))
                    .py(px(space::X8))
                    .gap(px(space::X2))
                    .mono()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(type_scale::MICRO))
                    .text_color(rgb(palette.secondary))
                    .child(format!("Soyeht {}", build_info::id()))
                    .children(build_info::profile_note())
                    .child(format!("{engine} \u{b7} ACP v1")),
            )
    }
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Setup => Icon::ListChecks,
        Section::Appearance => Icon::Palette,
        Section::Harnesses => Icon::Cpu,
        Section::Usage => Icon::Gauge,
        Section::Skills => Icon::Skills,
        Section::Voice => Icon::Mic,
        Section::Privacy => Icon::Shield,
    }
}

/// A page of Preferences: its title with the actions that belong to it at the right, then the
/// sentence that says what it is and its content, which scroll under that line.
pub(super) fn page(
    palette: &Palette,
    title: &str,
    summary: Option<&str>,
    actions: Option<Div>,
    content: Div,
) -> Div {
    column()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(
            row()
                .flex_none()
                .min_h(px(space::X16 + control::HEIGHT))
                .gap(px(space::X10))
                .pt(px(space::X16))
                .pl(px(desktop::PREFERENCES_SIDE_PADDING))
                // The close button is drawn over the end of this line.
                .pr(px(desktop::PREFERENCES_SIDE_PADDING
                    + sheet_tokens::CLOSE_SIZE
                    + space::X10))
                .child(
                    div()
                        .flex_1()
                        .ui_semibold(type_scale::HEADING)
                        .child(SharedString::from(title.to_owned())),
                )
                .children(actions),
        )
        .child(
            column()
                .id(id("preferences-page", title))
                .debug_selector(|| "preferences-page".to_owned())
                .flex_1()
                .min_h_0()
                .mt(px(space::X8))
                .overflow_y_scroll()
                .child(
                    column()
                        .flex_none()
                        .w_full()
                        .gap(px(space::X16))
                        .pt(px(space::X8))
                        .pb(px(space::X16))
                        .px(px(desktop::PREFERENCES_SIDE_PADDING))
                        .children(summary.map(|summary| {
                            caption(palette).child(SharedString::from(summary.to_owned()))
                        }))
                        .child(content),
                ),
        )
}

/// A row of a page: no card, a hairline under it. The caller pads it and says what it holds.
pub(super) fn flat_row(palette: &Palette) -> Div {
    div().border_b_1().border_color(rgb(palette.well))
}

/// A button of a page: a hairline with an ink label and an optional icon, 32 high.
pub(super) fn hairline_button(
    palette: &Palette,
    key: SharedString,
    glyph: Option<Icon>,
    label: &str,
) -> gpui::Stateful<Div> {
    let button = hairline_box(palette)
        .id(key)
        .h(px(control::HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .px(px(space::X14))
        .gap(px(space::X6))
        .ui_semibold(type_scale::CAPTION)
        .text_color(rgb(palette.ink))
        .cursor_pointer()
        .active(|style| style.opacity(crate::theme::pane_interior::PRESSED_OPACITY))
        .own_press()
        .children(glyph.map(|glyph| icon(glyph, desktop::INLINE_GLYPH, palette.ink)))
        .child(SharedString::from(label.to_owned()));
    focus_ring(button, true, palette)
}
