//! The fields the forms and sheets of the window share: a bold muted label over a text area in a
//! well, and the one-line field of a form's title.

use super::ui::{chrome_text, column, field_well};
use crate::{
    composer_field::ComposerField,
    theme::{Palette, layout, space, type_scale},
};
use gpui::{Div, Entity, FontWeight, ParentElement, Styled, px, rgb};

/// The small bold muted heading over a field or a group of a form.
pub fn label(palette: &Palette, text: &str) -> Div {
    chrome_text(FontWeight::BOLD, type_scale::SMALL)
        .text_color(rgb(palette.muted))
        .child(text.to_owned())
}

/// A text area in a well, over its label.
pub fn editor(palette: &Palette, title: &str, field: &Entity<ComposerField>, height: f32) -> Div {
    column()
        .gap(px(space::X8))
        .child(label(palette, title))
        .child(
            field_well(palette, field, height)
                .px(px(space::X10))
                .py(px(space::X8))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(type_scale::CAPTION))
                .child(field.clone()),
        )
}

/// A one-line field in a well as tall as the forms' title field.
pub fn single_line(palette: &Palette, field: &Entity<ComposerField>) -> Div {
    field_well(palette, field, layout::TASK_FIELD_HEIGHT)
        .px(px(space::X14))
        .flex()
        .items_center()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(type_scale::LABEL))
        .child(field.clone())
}

/// A line of a form's row that names what the row chooses: the control size, in the secondary ink.
pub fn row_label(palette: &Palette, text: &str) -> Div {
    chrome_text(FontWeight::SEMIBOLD, type_scale::CONTROL)
        .text_color(rgb(palette.secondary))
        .child(text.to_owned())
}
