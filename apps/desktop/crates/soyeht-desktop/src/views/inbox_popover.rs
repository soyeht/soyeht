//! The needs-you picker as the Mac's `NeedsYouPicker` draws it (contract 24): a search line, the
//! filters, and a row for each agent pane with its state dot, its workspace and pane, and one
//! line of what the agent said. The rows and their order are `soyeht_client::needs_you`'s; the
//! keys and the choice are `inbox_flow`'s.

use super::{menus::row_frame, pane::dot_color, prelude::*, switch_popover::search_field, ui::dot};
use crate::theme::{Palette, layout, space, type_scale};
use soyeht_client::needs_you::{Filter, Row};

impl Workbench {
    /// The body of the picker's popup.
    pub(super) fn inbox_popover(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let (rows, chosen) = self.inbox_rows(cx);
        let Some(draft) = self.inbox.as_ref() else {
            return column();
        };
        let (search, filter) = (draft.search.clone(), draft.filter);
        search.update(cx, |field, _| field.style(palette, "Search agents"));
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
            .child(
                row().gap(px(space::X6)).children(
                    Filter::ALL
                        .map(|candidate| filter_chip(candidate, candidate == filter, palette, cx)),
                ),
            )
            .child(
                div()
                    .id("needs-you-list")
                    .max_h(px(layout::NEEDS_YOU_LIST_MAXIMUM_HEIGHT))
                    .flex_none()
                    .overflow_y_scroll()
                    .child(if list.is_empty() {
                        column().child(empty_note(palette))
                    } else {
                        super::menus::list(list)
                    }),
            )
    }
}

fn empty_note(palette: &Palette) -> Div {
    div()
        .px(px(space::X10))
        .py(px(space::X7))
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.muted))
        .child("No agent panes here.")
}

/// A filter of the list: the chosen one sits on the well.
fn filter_chip(
    filter: Filter,
    chosen: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    row_frame(
        palette,
        &format!("needs-you-filter-{}", filter.title()),
        chosen,
        true,
    )
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
        this.choose_inbox_filter(filter, cx);
    }))
    .child(filter.title())
    .into_any_element()
}

/// One pane: its dot, `workspace / pane` over what the agent said, and the state's word.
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
        chosen,
        true,
    )
    .h(px(layout::NEEDS_YOU_ROW_HEIGHT))
    .flex_none()
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
        this.open_inbox_row(&pane_id, window, cx);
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
    .child(
        div()
            .flex_none()
            .text_size(px(type_scale::SMALL))
            .text_color(rgb(color))
            .child(shown.state.label()),
    )
    .into_any_element()
}
