//! A choice of the avatar screen that is not a provider: a label with what is chosen in a select, which
//! opens the options under it ("Model", "Effort", "Language", "Voice").

use super::{form_fields::row_label, menus, prelude::*, ui::select_box};
use crate::{
    avatar_settings_ui::{self as ui_state, Choice},
    theme::{Palette, sheet, space},
};
use soyeht_client::avatar_settings::Sheet;

/// What one such row says and does.
pub(super) struct Detail<'a> {
    pub key: &'static str,
    pub title: (Icon, &'static str),
    pub choice: Choice,
    pub chosen: &'a str,
    /// The name of the choice that leaves it to the provider (the empty id), when there is one.
    pub first: Option<&'static str>,
    /// The options: an id and the name the person reads.
    pub entries: Vec<(String, String)>,
    /// What choosing an id does to the draft.
    pub set: fn(&mut Sheet, &str),
}

/// A label on the left and, on the right, what is chosen: the select opens the choices under it.
pub(super) fn choice_row(
    palette: &'static Palette,
    key: &'static str,
    (glyph, title): (Icon, &str),
    value: String,
    open: bool,
    choice: Choice,
    cx: &mut Context<Workbench>,
) -> Div {
    row()
        .min_h(px(sheet::ROW_HEIGHT))
        .gap(px(space::X10))
        .child(row_label(palette, title).flex_1())
        .child(
            select_box(palette, key, glyph, SharedString::from(value), open).on_click(cx.listener(
                move |this, _: &ClickEvent, window, cx| {
                    ui_state::toggle_choice(this, choice, window, cx);
                },
            )),
        )
}

/// A choice's row and, while it is open, its list under it, as one block: the block carries the
/// anchor the sheet scrolls to when the list opens, so the pill is in view with its list.
pub(super) fn choice_block(
    drawing: &super::avatar_settings::Drawing,
    key: &'static str,
    choice: Choice,
    row: Div,
    list: Option<Div>,
) -> gpui::Stateful<Div> {
    column()
        .id(SharedString::from(format!("{key}-block")))
        .gap(px(space::X8))
        .anchor_scroll(Some(drawing.ui.anchor(choice)))
        .child(row)
        .children(list)
}

/// `section` with the row of `detail` under it, and its options while the row is open. A list
/// with nothing to offer adds nothing.
pub(super) fn detail_rows(
    section: Div,
    drawing: &super::avatar_settings::Drawing,
    detail: Detail,
    cx: &mut Context<Workbench>,
) -> Div {
    let palette = drawing.palette;
    let Detail {
        key,
        title,
        choice,
        chosen,
        first,
        entries,
        set,
    } = detail;
    if entries.is_empty() {
        return section;
    }
    let value = entries
        .iter()
        .find(|(id, _)| id == chosen)
        .map(|(_, name)| name.clone())
        .or_else(|| first.map(str::to_owned))
        .unwrap_or_else(|| entries[0].1.clone());
    let open = drawing.ui.choice == Some(choice);
    let row = choice_row(palette, key, title, value, open, choice, cx);
    if !open {
        return section.child(choice_block(drawing, key, choice, row, None));
    }
    let rows = first
        .map(|name| (String::new(), name.to_owned()))
        .into_iter()
        .chain(entries)
        .map(|(id, name)| {
            let item = menus::choice(palette, &format!("{key}-{id}"), name, id == chosen);
            menus::on_pick(item, cx, move |this, cx| {
                ui_state::choose(this, cx, |sheet, _| set(sheet, &id));
            })
        })
        .collect();
    section.child(choice_block(
        drawing,
        key,
        choice,
        row,
        Some(menus::list(rows)),
    ))
}
