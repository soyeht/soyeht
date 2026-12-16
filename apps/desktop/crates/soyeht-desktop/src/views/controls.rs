//! The flat controls of a floating surface: a field's box, a select and the switch. Every one is
//! `canvas` under a 1 px hairline of `well`, with nothing raised or inset (ADR 0191).

use super::ui::{OwnPress, Typeface, icon, row};
use crate::{
    assets::Icon,
    theme::{Palette, control, desktop, menu, space, type_scale},
};
use gpui::{
    App, BorderStyle, Div, ElementId, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, canvas, div, prelude::FluentBuilder, px, quad, rgb, transparent_black,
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
    crate::composer_field::focus_on_press(
        control_box(palette)
            .relative()
            .h(px(height))
            .overflow_hidden()
            .child(focus_ring(field.focus_handle(cx), palette.accent)),
        field,
    )
}

/// The border of a field that has the keyboard, painted over the box's hairline. It is drawn, not
/// styled through a focus handle of the box: the field is already a tab stop on its own handle, and
/// a second node for the same handle makes Shift+Tab from the field land on its own box and never
/// leave it.
fn focus_ring(field: gpui::FocusHandle, accent: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if field.is_focused(window) {
                window.paint_quad(quad(
                    bounds.dilate(px(desktop::HAIRLINE)),
                    px(control::RADIUS),
                    transparent_black(),
                    px(control::FOCUS_WIDTH),
                    rgb(accent),
                    BorderStyle::Solid,
                ));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A control box whose children sit in a row, centered across it.
fn inline_box(palette: &Palette) -> Div {
    control_box(palette).flex().flex_row().items_center()
}

/// A line of a field's box: its content centered, the padding of a field, the face of a field's text.
pub fn field_row(palette: &Palette) -> Div {
    inline_box(palette)
        .px(px(space::X10))
        .ui_medium(type_scale::CAPTION)
}

/// A flat block that holds one thing or a few lines (a form, a request, a declaration list): a
/// hairline sets it off from what is above it; there is no card and no fill. The caller says how
/// its content flows.
pub fn flat_block(palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(space::X10))
        .py(px(space::X14))
        .border_t_1()
        .border_color(rgb(palette.well))
}

/// The box that holds the choices of a segmented control side by side.
pub fn segments_box(palette: &Palette) -> Div {
    inline_box(palette)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        composer_field::{ComposerField, new_form_field},
        theme::ThemeName,
    };
    use gpui::{Context, Entity, IntoElement, Render, TestAppContext, Window, div};

    /// Three fields of a form, each in the box every form draws.
    struct Form(Vec<Entity<ComposerField>>);

    impl Render for Form {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = ThemeName::DEFAULT.palette();
            div().children(
                self.0.iter().map(|field| {
                    field_box(palette, field, control::HEIGHT, cx).child(field.clone())
                }),
            )
        }
    }

    fn focused(cx: &mut gpui::VisualTestContext, form: &Entity<Form>) -> Option<usize> {
        cx.update(|window, cx| {
            form.read(cx)
                .0
                .iter()
                .position(|field| field.focus_handle(cx).is_focused(window))
        })
    }

    /// Draws the form's window once, as the platform does between two key presses.
    fn draw(cx: &mut gpui::VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear();
        });
    }

    #[gpui::test]
    fn tab_and_shift_tab_walk_the_fields_of_a_form_and_leave_each_one(cx: &mut TestAppContext) {
        let palette = ThemeName::DEFAULT.palette();
        let (form, cx) =
            cx.add_window_view(|_, cx| Form((0..3).map(|_| new_form_field(palette, cx)).collect()));
        draw(cx);
        cx.update(|window, cx| {
            let first = form.read(cx).0[0].focus_handle(cx);
            window.focus(&first, cx);
        });
        draw(cx);
        assert_eq!(focused(cx, &form), Some(0));
        for expected in [1, 2, 0] {
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert_eq!(focused(cx, &form), Some(expected), "Tab");
        }
        for expected in [2, 1, 0] {
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            assert_eq!(focused(cx, &form), Some(expected), "Shift+Tab");
        }
    }
}
