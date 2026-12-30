//! The flat controls of a floating surface: a field's box, a select and the switch. Every one is
//! `canvas` under a 1 px hairline of `well`, with nothing raised or inset (ADR 0191).

use super::ui::{OwnPress, Typeface, icon, row};
use crate::{
    assets::Icon,
    theme::{Palette, control, desktop, menu, space, type_scale},
};
use gpui::{
    App, BorderStyle, Div, ElementId, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, Styled, canvas, div, prelude::FluentBuilder, px, quad, rgb,
    transparent_black,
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
            .child(field_focus_ring(field.focus_handle(cx), palette.accent)),
        field,
    )
}

/// The border of a field that has the keyboard, drawn just inside the box's hairline. It is drawn,
/// not styled through a focus handle of the box: the field is already a tab stop on its own handle,
/// and a second node for the same handle makes Shift+Tab from the field land on its own box and
/// never leave it. The box clips its children to the inside of its border, so the ring stays inside
/// that: a ring over the hairline would lose it to the clip, and at 100% scale all of it.
fn field_focus_ring(field: gpui::FocusHandle, accent: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if field.is_focused(window) {
                window.paint_quad(ring_quad(bounds, accent));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The ring of a field box whose inside (within the hairline) is `bounds`: its stroke is painted
/// within `bounds`, its corners the hairline's inner curve.
fn ring_quad(bounds: gpui::Bounds<gpui::Pixels>, accent: u32) -> gpui::PaintQuad {
    quad(
        bounds,
        px(control::RADIUS - desktop::HAIRLINE),
        transparent_black(),
        px(control::FOCUS_WIDTH),
        rgb(accent),
        BorderStyle::Solid,
    )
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
/// hairline sets it off from what is above it; there is no card and no fill. Its content is a
/// column of `X10` gaps and the block is `X14` above and below; a caller that wants other spacing
/// sets `.py` or `.gap` over it.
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

/// A choice of a segmented control that a click picks: a pointer, the hover fill while it is not
/// the chosen one, and a press of its own.
pub fn pickable_segment(
    palette: &Palette,
    key: impl Into<ElementId>,
    chosen: bool,
) -> gpui::Stateful<Div> {
    segment(palette, chosen)
        .id(key)
        .cursor_pointer()
        .when(!chosen, |frame| {
            frame.hover(|style| style.bg(rgb(palette.hover)))
        })
        .own_press()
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
    toned_switch(on, palette.accent, palette)
}

/// [`switch`] with the capsule of an on switch filled in `tone`: a warning for a switch that is
/// on and waiting.
pub fn toned_switch(on: bool, tone: u32, palette: &Palette) -> Div {
    row()
        .w(px(desktop::LOOP_TOGGLE_WIDTH))
        .h(px(desktop::LOOP_TOGGLE_HEIGHT))
        .p(px(space::X1))
        .rounded_full()
        .border_1()
        .border_color(rgb(if on { tone } else { palette.well }))
        .bg(rgb(if on { tone } else { palette.canvas }))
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

/// Makes `element` a stop of the Tab key, with a line of the accent around it while it has the
/// keyboard. Return and Space click it, as GPUI does for whatever has the focus. It is passed
/// over while it is not `reachable`.
pub(crate) fn tab_stop(el: Stateful<Div>, reachable: bool, palette: &Palette) -> Stateful<Div> {
    focus_ring(
        el.border_1().border_color(transparent_black()),
        reachable,
        palette,
    )
}

/// As [`tab_stop`], for an element that already has its own border.
pub(crate) fn focus_ring(el: Stateful<Div>, reachable: bool, palette: &Palette) -> Stateful<Div> {
    let accent = palette.accent;
    el.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
        window.prevent_default();
    })
    .when(reachable, |el| {
        el.tab_index(0)
            .tab_stop(true)
            .focus_visible(move |style| style.border_color(rgb(accent)))
    })
}

#[derive(Default)]
struct RepeatGuard(Option<(ElementId, &'static str)>);

impl gpui::Global for RepeatGuard {}

fn click_key(key: &str) -> Option<&'static str> {
    match key {
        "enter" => Some("enter"),
        "space" => Some("space"),
        _ => None,
    }
}

/// Refuses auto-repeat of Return and Space, and keys pressed on another control, on a destructive
/// or security-relevant control.
pub(crate) fn refuse_key_repeat(mut element: gpui::Stateful<Div>) -> gpui::Stateful<Div> {
    let id = element.interactivity().element_id.clone();
    let up_id = id.clone();
    element
        .capture_key_down(move |event, _, cx| {
            let guard = cx.default_global::<RepeatGuard>();
            match click_key(&event.keystroke.key) {
                Some(_) if event.is_held => {
                    guard.0 = None;
                    cx.stop_propagation();
                }
                Some(key) => guard.0 = id.clone().map(|id| (id, key)),
                None => guard.0 = None,
            }
        })
        .capture_key_up(move |event, _, cx| {
            if let Some(key) = click_key(&event.keystroke.key)
                && cx
                    .default_global::<RepeatGuard>()
                    .0
                    .take()
                    .is_none_or(|(id, k)| up_id.as_ref() != Some(&id) || k != key)
            {
                cx.stop_propagation();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        composer_field::{ComposerField, new_form_field},
        theme::ThemeName,
    };
    use gpui::{Bounds, Context, Entity, IntoElement, Pixels, Render, TestAppContext, Window, div};
    use std::{cell::RefCell, rc::Rc};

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

    /// What a probe saw: the bounds it was given and the clip it was painted under.
    type Seen = Rc<RefCell<Vec<(Bounds<Pixels>, Bounds<Pixels>)>>>;

    /// The boxes of a form with a probe next to each ring, which records the bounds the ring is
    /// given and the clip it is painted under.
    struct Probed(Vec<Entity<ComposerField>>, Seen);

    impl Render for Probed {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = ThemeName::DEFAULT.palette();
            let seen = self.1.clone();
            div().children(self.0.iter().map(|field| {
                let seen = seen.clone();
                field_box(palette, field, control::HEIGHT, cx).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            seen.borrow_mut()
                                .push((bounds, window.content_mask().bounds));
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            }))
        }
    }

    #[gpui::test]
    fn the_ring_is_painted_inside_the_clip_of_its_box(cx: &mut TestAppContext) {
        let palette = ThemeName::DEFAULT.palette();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let probe = seen.clone();
        let (_, cx) = cx.add_window_view(|_, cx| {
            Probed((0..2).map(|_| new_form_field(palette, cx)).collect(), probe)
        });
        draw(cx);
        let seen = seen.borrow();
        assert!(!seen.is_empty(), "the probe painted");
        for (bounds, clip) in seen.iter() {
            let ring = ring_quad(*bounds, palette.accent).bounds;
            assert_eq!(
                ring.intersect(clip),
                ring,
                "ring {ring:?} is cut by clip {clip:?}"
            );
            // The clip is the inside of the hairline: the box is one hairline wider on each side.
            assert!(clip.size.width < bounds.size.width + px(2.0 * desktop::HAIRLINE) + px(0.01));
        }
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
