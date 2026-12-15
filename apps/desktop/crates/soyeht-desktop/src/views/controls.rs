//! The flat controls of a floating surface: a field's box, a select and the switch. Every one is
//! `canvas` under a 1 px hairline of `well`, with nothing raised or inset (ADR 0191).

use super::ui::{OwnPress, Typeface, icon, row};
use crate::{
    assets::Icon,
    theme::{Palette, control, desktop, menu, space, type_scale},
};
use gpui::{
    AbsoluteLength, App, Div, ElementId, Focusable, InteractiveElement, ParentElement,
    SharedString, StyleRefinement, Styled, div, prelude::FluentBuilder, px, rgb,
};

/// The box of a text field, a search field and a select: `canvas` under a 1 px hairline, as tall as
/// a control and rounded as one, with nothing raised or inset. A press anywhere in it gives `field`
/// the keyboard, whatever the text inside is tall. While `field` has the keyboard its border is
/// `control::FOCUS_WIDTH` of `accent` and nothing else changes. The caller pads it and says what it
/// holds.
pub fn field_box(
    palette: &Palette,
    field: &gpui::Entity<crate::composer_field::ComposerField>,
    height: f32,
    cx: &App,
) -> Div {
    let accent = palette.accent;
    crate::composer_field::focus_on_press(
        control_box(palette)
            .h(px(height))
            .overflow_hidden()
            .track_focus(&field.focus_handle(cx))
            .focus(move |style| focus_ring(style, accent)),
        field,
    )
}

/// The border of a field that has the keyboard: wider, and the accent.
fn focus_ring(mut style: StyleRefinement, accent: u32) -> StyleRefinement {
    let width = Some(AbsoluteLength::from(px(control::FOCUS_WIDTH)));
    style.border_widths.top = width;
    style.border_widths.right = width;
    style.border_widths.bottom = width;
    style.border_widths.left = width;
    style.border_color(rgb(accent))
}

/// A line of a field's box: its content centered, the padding of a field, the face of a field's text.
pub fn field_row(palette: &Palette) -> Div {
    control_box(palette)
        .flex()
        .flex_row()
        .items_center()
        .px(px(space::X10))
        .ui_medium(type_scale::CAPTION)
}

/// The box that holds the choices of a segmented control side by side.
pub fn segments_box(palette: &Palette) -> Div {
    control_box(palette)
        .flex()
        .flex_row()
        .items_center()
        .p(px(desktop::EFFORT_SEGMENT_INSET))
        .gap(px(space::X2))
}

/// One choice of a segmented control: the chosen one has the hover fill and the ink, the others the
/// secondary ink.
pub fn segment(palette: &Palette, chosen: bool) -> Div {
    div()
        .flex_1()
        .py(px(space::X6))
        .flex()
        .justify_center()
        .rounded(px(menu::ROW_RADIUS))
        .ui()
        .chosen_weight(chosen)
        .text_size(px(type_scale::CONTROL))
        .text_color(rgb(if chosen {
            palette.ink
        } else {
            palette.secondary
        }))
        .when(chosen, |frame| frame.bg(rgb(palette.hover)))
}

/// A hairline of `well` around nothing, with the control radius: a secondary button.
pub fn hairline_box(palette: &Palette) -> Div {
    div()
        .border_1()
        .border_color(rgb(palette.well))
        .rounded(px(control::RADIUS))
}

/// The flat box every field and select of a floating surface shares: `canvas` inside a hairline.
pub fn control_box(palette: &Palette) -> Div {
    hairline_box(palette).bg(rgb(palette.canvas))
}

/// A select that opens or closes the choices of an option: an icon, the value and a chevron that
/// turns over while the choices are open, in the flat box of a control. What a click does is the
/// caller's to attach.
pub fn select_box(
    palette: &'static Palette,
    key: impl Into<ElementId>,
    glyph: Icon,
    text: impl Into<SharedString>,
    open: bool,
) -> gpui::Stateful<Div> {
    let chevron = if open {
        Icon::ChevronUp
    } else {
        Icon::ChevronDown
    };
    field_row(palette)
        .id(key)
        .h(px(control::HEIGHT))
        .flex_none()
        .gap(px(space::X6))
        .text_color(rgb(palette.ink))
        .child(icon(glyph, desktop::INLINE_GLYPH, palette.secondary))
        .child(div().truncate().child(text.into()))
        .child(icon(chevron, desktop::CHEVRON_GLYPH, palette.muted))
        .cursor_pointer()
        .own_press()
}

/// The on/off switch: an accent capsule with the knob on the right when on, a hairline capsule
/// with the knob on the left when off.
pub fn switch(on: bool, palette: &Palette) -> Div {
    row()
        .w(px(desktop::LOOP_TOGGLE_WIDTH))
        .h(px(desktop::LOOP_TOGGLE_HEIGHT))
        .p(px(space::X1))
        .rounded_full()
        .border_1()
        .border_color(rgb(if on { palette.accent } else { palette.well }))
        .bg(rgb(if on { palette.accent } else { palette.canvas }))
        .when(on, |track| track.justify_end())
        .child(
            div()
                .size(px(desktop::LOOP_TOGGLE_KNOB))
                .rounded_full()
                .bg(rgb(if on {
                    palette.on_accent
                } else {
                    palette.secondary
                })),
        )
}
