//! The Appearance panel of Preferences, as the Mac's: a card for each of the nine themes, with a
//! swatch of the theme's own surfaces, the name and a check.

use super::{
    preferences::page,
    theme_swatch::swatch,
    ui::{Typeface, column, grow, icon, id, row},
};
use crate::{
    assets::Icon,
    theme::{Palette, ThemeName, desktop, radius, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, div, px, rgb,
};

impl Workbench {
    /// The Appearance panel: the themes in two columns.
    pub(super) fn appearance_page(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        // The cards wrap: two to a line while the page is wide, one in a narrow window.
        let cards: Vec<AnyElement> = ThemeName::ALL
            .iter()
            .map(|&theme| theme_card(theme, theme == self.theme, palette, cx))
            .collect();
        page(
            palette,
            "Appearance",
            Some("Choose one neomorphic theme for every Soyeht window and pane."),
            None,
            column()
                .gap(px(space::X12))
                .child(row().flex_wrap().gap(px(space::X12)).children(cards))
                .child(
                    div()
                        .ui()
                        .text_size(px(type_scale::SMALL))
                        .text_color(rgb(palette.secondary))
                        .child("Your choice applies immediately."),
                ),
        )
    }
}

/// One theme: the swatch, its name and whether it is the chosen one.
fn theme_card(
    theme: ThemeName,
    selected: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let own = theme.palette();
    row()
        .id(id("theme", theme.display_name()))
        .w(px(desktop::THEME_CARD_WIDTH))
        .min_h(px(desktop::THEME_CARD_HEIGHT))
        .flex_none()
        .gap(px(space::X12))
        .p(px(space::X12))
        .rounded(px(radius::CONTROL))
        .border(px(if selected {
            desktop::THEME_CARD_SELECTED_BORDER
        } else {
            desktop::HAIRLINE
        }))
        .border_color(rgb(if selected {
            palette.accent
        } else {
            palette.well
        }))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.select_theme(theme, cx);
        }))
        .child(swatch(own))
        .child(
            grow()
                .truncate()
                .ui()
                .text_size(px(type_scale::CAPTION))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .child(theme.display_name()),
        )
        .child(if selected {
            div()
                .size(px(desktop::THEME_CHECK_SIZE))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(palette.accent))
                .child(icon(Icon::Check, desktop::CHECK_GLYPH, palette.on_accent))
                .into_any_element()
        } else {
            icon(Icon::Circle, desktop::THEME_CHECK_SIZE, palette.secondary).into_any_element()
        })
        .into_any_element()
}
