//! The needs-you picker as the Mac's `NeedsYouPicker` draws it (contract 24): a search line, the
//! filters, and a row for each agent pane, and each terminal whose harness tells its state, with
//! its state dot, its workspace and pane, and one line of what the agent said. The rows and their
//! order are `soyeht_client::needs_you`'s; the keys and the choice are `inbox_flow`'s.

use super::{
    menus::{check_slot, row_frame},
    pane::dot_color,
    prelude::*,
    switch_popover::search_field,
    ui::{dot, pickable_segment, segments_box, state_word},
};
use crate::inbox_flow::Listing;
use crate::theme::{Palette, layout, space, type_scale};
use soyeht_client::needs_you::{Filter, Row};

/// The body of the picker's popup.
pub(super) fn inbox_popover(
    palette: &'static Palette,
    workbench: &mut Workbench,
    cx: &mut Context<Workbench>,
) -> Div {
    let state = &workbench.state;
    let Some(Listing {
        rows,
        chosen,
        search,
        filter,
        scroll,
    }) = workbench
        .inbox
        .as_mut()
        .map(|inbox| inbox.listing(state, cx))
    else {
        return column();
    };
    search.update(cx, |field, _| {
        field.style(palette, "Search agents");
        // The arrows and Return belong to the list while the picker is open.
        field.complete_with_list(true);
    });
    let list: Vec<AnyElement> = rows
        .iter()
        .map(|shown| {
            inbox_row(
                shown,
                chosen.as_deref() == Some(&shown.pane_id),
                palette,
                cx,
            )
        })
        .collect();
    column()
        .w(px(layout::NEEDS_YOU_PICKER_WIDTH))
        .gap(px(space::X8))
        .child(search_field(search, palette))
        .child(segments_box(palette).children(
            Filter::ALL.map(|candidate| filter_chip(candidate, candidate == filter, palette, cx)),
        ))
        .child(
            div()
                .id("needs-you-list")
                .max_h(px(layout::NEEDS_YOU_LIST_MAXIMUM_HEIGHT))
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(space::X2))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .when(list.is_empty(), |body| body.child(empty_note(palette)))
                .children(list),
        )
}

fn empty_note(palette: &Palette) -> Div {
    div()
        .px(px(space::X10))
        .py(px(space::X7))
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.muted))
        .child("No agent panes here.")
}

/// A filter of the list, a choice of a segmented control: the chosen one has the hover fill.
fn filter_chip(
    filter: Filter,
    chosen: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    pickable_segment(palette, id("needs-you-filter", filter.title()), chosen)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if let Some(inbox) = this.inbox.as_mut() {
                inbox.set_filter(filter);
            }
            cx.notify();
        }))
        .child(filter.title())
        .into_any_element()
}

/// One pane: its dot, `workspace / pane` over what the agent said, and the state's word. A press
/// opens the pane and does nothing else: a request is answered in the pane, and a terminal's in the
/// terminal (contract 24, section 1.1).
fn inbox_row(
    shown: &Row,
    chosen: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let pane_id = shown.pane_id.clone();
    let color = dot_color(shown.state.dot(), palette);
    row_frame(
        palette,
        &format!("needs-you-row-{}", shown.pane_id),
        (layout::NEEDS_YOU_ROW_HEIGHT, chosen, true),
    )
    // The row the keyboard is on has the hover fill and the check, never a fill of its own.
    .when(chosen, |frame| frame.bg(rgb(palette.hover)))
    .flex_none()
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
        crate::inbox_flow::open_row(this, &pane_id, window, cx);
    }))
    .child(dot(color))
    .child(
        grow()
            .child(
                div()
                    .truncate()
                    .text_color(rgb(palette.ink))
                    .child(format!("{} / {}", shown.workspace_name, shown.pane_name)),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(type_scale::SMALL))
                    .text_color(rgb(palette.secondary))
                    .child(shown.summary.clone()),
            ),
    )
    .child(state_word(color, shown.state.label()))
    .child(check_slot(palette, chosen))
    .into_any_element()
}
