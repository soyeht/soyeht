//! The fields the forms and sheets of the window share: a small secondary label over a text area,
//! and the one-line field of a form's title. Every field is the flat box of a control (`canvas`
//! under a hairline), never a well.

use super::ui::{Typeface, UiSemibold, column, field_box};
use crate::{
    composer_field::ComposerField,
    theme::{Palette, control, space, type_scale},
};
use gpui::{App, Div, Entity, ParentElement, Styled, div, px, rgb};

/// The small secondary heading over a field or a group of a form, in sentence case.
pub fn label(palette: &Palette, text: &str) -> Div {
    div()
        .ui_semibold(type_scale::CONTROL)
        .text_color(rgb(palette.secondary))
        .child(text.to_owned())
}

/// Whether nothing was typed in any of a form's `fields`.
pub(crate) fn untouched(fields: &[&Entity<ComposerField>], cx: &App) -> bool {
    fields.iter().all(|field| field.read(cx).draft().is_blank())
}

/// A text area in a box, under its label.
pub fn editor(
    palette: &Palette,
    title: &str,
    (field, height): (&Entity<ComposerField>, f32),
    cx: &App,
) -> Div {
    column()
        .gap(px(space::X6))
        .child(label(palette, title))
        .child(
            field_box(palette, field, height, cx)
                .px(px(space::X12))
                .py(px(space::X10))
                .ui_medium(type_scale::CAPTION)
                .child(field.clone()),
        )
}

/// A one-line field as tall as a control.
pub fn single_line(palette: &Palette, field: &Entity<ComposerField>, cx: &App) -> Div {
    field_box(palette, field, control::HEIGHT, cx)
        .px(px(space::X10))
        .flex()
        .items_center()
        .ui_medium(type_scale::CAPTION)
        .child(field.clone())
}

/// The name of what a row of a form chooses, on the left of the row: the label's weight and size,
/// in the ink.
pub fn row_label(palette: &Palette, text: &str) -> Div {
    div()
        .ui_medium(type_scale::CAPTION)
        .text_color(rgb(palette.ink))
        .child(text.to_owned())
}
