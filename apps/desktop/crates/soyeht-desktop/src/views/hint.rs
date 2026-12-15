//! The tooltip of an element, as the Mac's `.help` gives its controls: a small floating surface of
//! the palette with the hint in it.

use super::ui::Typeface;
use crate::{
    neo::{self, Float},
    theme::{Palette, desktop, radius, space, type_scale},
};
use gpui::{
    AnyView, App, AppContext, Context, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, px, rgb,
};

/// What a tooltip says, on a small floating surface of the palette.
struct Hint {
    text: SharedString,
    palette: &'static Palette,
}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        neo::floating(self.palette, Float::Menu, radius::COMPACT)
            .relative()
            .child(super::overlay::footprint())
            .max_w(px(desktop::TOOLTIP_MAX_WIDTH))
            .px(px(space::X8))
            .py(px(space::X4))
            .ui_medium(type_scale::CONTROL)
            .text_color(rgb(self.palette.ink))
            .child(self.text.clone())
    }
}

/// The tooltip of an element, as the Mac's `.help` gives its controls: `.tooltip(hint(..))`.
pub fn hint(
    text: impl Into<SharedString>,
    palette: &'static Palette,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| {
        cx.new(|_| Hint {
            text: text.clone(),
            palette,
        })
        .into()
    }
}
