//! The picture of a theme on its card of the Appearance page: its own raised plate and inset well
//! on its own canvas. It is a drawing of the theme, not a surface of the window, so it is the one
//! place a raised or inset surface is drawn inside Preferences.

use crate::{
    neo,
    theme::{Palette, desktop, elevation, radius, space},
};
use gpui::{Div, ParentElement, Styled, div, px, rgb};

/// A theme's own surfaces on its own canvas: a raised plate with the accent, and a well.
pub(super) fn swatch(own: &'static Palette) -> Div {
    div()
        .relative()
        .w(px(desktop::SWATCH_WIDTH))
        .h(px(desktop::SWATCH_HEIGHT))
        .flex_none()
        .rounded(px(radius::CONTROL))
        .bg(rgb(own.canvas))
        .overflow_hidden()
        .child(
            neo::raised(own, radius::COMPACT, elevation::TOGGLE)
                .absolute()
                .left(px(desktop::SWATCH_PLATE_LEFT))
                .top(px(
                    (desktop::SWATCH_HEIGHT - desktop::SWATCH_PLATE_HEIGHT) / 2.0
                ))
                .w(px(desktop::SWATCH_PLATE_WIDTH))
                .h(px(desktop::SWATCH_PLATE_HEIGHT))
                .child(
                    div()
                        .absolute()
                        .left(px(space::X8))
                        .top(px((desktop::SWATCH_PLATE_HEIGHT
                            - desktop::SWATCH_ACCENT_HEIGHT)
                            / 2.0))
                        .w(px(space::X6))
                        .h(px(desktop::SWATCH_ACCENT_HEIGHT))
                        .rounded_full()
                        .bg(rgb(own.accent)),
                ),
        )
        .child(
            neo::well(own, radius::PILL, desktop::WELL_DEPTH)
                .absolute()
                .left(px(desktop::SWATCH_WELL_LEFT))
                .top(px(
                    (desktop::SWATCH_HEIGHT - desktop::SWATCH_WELL_SIZE) / 2.0
                ))
                .size(px(desktop::SWATCH_WELL_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(space::X5)).rounded_full().bg(rgb(own.ink))),
        )
}
