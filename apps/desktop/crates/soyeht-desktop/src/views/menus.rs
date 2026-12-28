//! Popup menus: a flat floating card that opens beside the control that asked for it and closes
//! when the person clicks anywhere else. Rows have fixed heights, one hover fill and one signal
//! for the chosen row, a check (`docs/design`, proposal C).

use super::ui::{OwnPress, Typeface, UiSemibold, bounds_probe, column, icon, id, row};
use crate::{
    assets::Icon,
    neo::{self, Float},
    popup_fit::{self, Extent, Side, Want},
    theme::{Palette, desktop, layout, menu, pane_interior, radius, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    Anchor, Anchored, AnyElement, App, ClickEvent, Context, Div, FontWeight, Global, Pixels, Point,
    ScrollHandle, SharedString, Stateful, Svg, anchored, deferred, div, point, prelude::*, px, rgb,
};

/// What the popups of a frame know of the window: how tall it is, and where the control of the
/// popup that is open was laid out (a popup reports it from its first frame, and the window
/// draws the next with it).
#[derive(Default)]
struct Frame {
    window_height: Option<f32>,
    control: Option<Extent>,
}

impl Global for Frame {}

/// Tells the popups how tall the window is. Called by every frame of the window.
pub fn window_measured(height: f32, cx: &mut App) {
    cx.default_global::<Frame>().window_height = Some(height);
}

/// Forgets where the control of the last popup was: the next popup is of another control.
pub fn control_forgotten(cx: &mut App) {
    cx.default_global::<Frame>().control = None;
}

/// `body` opened below or beside the element it is placed in, as tall as the Mac's popover at
/// most. The element must be `relative`.
pub fn popup(
    palette: &Palette,
    anchor: Anchor,
    offset: (f32, f32),
    body: Div,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    popup_up_to(
        palette,
        anchor,
        offset,
        layout::WORKSPACE_OVERFLOW_POPOVER_MAXIMUM_HEIGHT,
        body,
        cx,
    )
}

/// As [`popup`], for a card that may grow to `max_height` before it scrolls. The card is cut to
/// the room the window has on the side it opens on, and opens on the other side of its element
/// when there is more room there (`popup_fit`).
pub fn popup_up_to(
    palette: &Palette,
    anchor: Anchor,
    offset: (f32, f32),
    max_height: f32,
    body: Div,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    popup_anchored(anchor, offset, max_height, cx, |max_height, cx| {
        card(palette, max_height, body, cx)
    })
}

/// As [`popup`], for a scrollable list of rows whose `scroll` handle can bring a
/// keyboard-highlighted row into view.
pub fn popup_list(
    palette: &Palette,
    anchor: Anchor,
    offset: (f32, f32),
    items: Vec<AnyElement>,
    scroll: &ScrollHandle,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    popup_anchored(
        anchor,
        offset,
        layout::WORKSPACE_OVERFLOW_POPOVER_MAXIMUM_HEIGHT,
        cx,
        |max_height, cx| {
            card_frame(palette, max_height, cx)
                .gap(px(space::X2))
                .max_w(px(menu::MAX_WIDTH))
                .track_scroll(scroll)
                .children(items)
        },
    )
}

fn popup_anchored(
    anchor: Anchor,
    offset: (f32, f32),
    max_height: f32,
    cx: &mut Context<Workbench>,
    build_card: impl FnOnce(f32, &mut Context<Workbench>) -> Stateful<Div>,
) -> AnyElement {
    let prefer = if matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight) {
        Side::Above
    } else {
        Side::Below
    };
    let want = Want {
        prefer,
        offset: offset.1,
        height: max_height,
        gap: popup_fit::GAP,
    };
    let frame = cx.default_global::<Frame>();
    let fit = popup_fit::fit(want, frame.control, frame.window_height.unwrap_or(f32::MAX));
    let anchor = if fit.side == prefer {
        anchor
    } else {
        across(anchor)
    };
    let workbench = cx.entity();
    let probe = bounds_probe(move |bounds, cx| {
        let top = f32::from(bounds.origin.y);
        let extent = Extent {
            top,
            bottom: top + f32::from(bounds.size.height),
        };
        let frame = cx.default_global::<Frame>();
        if frame.control != Some(extent) {
            frame.control = Some(extent);
            workbench.update(cx, |_, cx| cx.notify());
        }
    });
    // The overlay is as large as the element, so that the probe measures it; the card is
    // placed from the element's top left corner.
    float_card(
        anchored()
            .anchor(anchor)
            .offset(point(px(offset.0), px(fit.offset))),
        build_card(fit.max_height, cx),
    )
    .size_full()
    .child(probe)
    .into_any_element()
}

/// The card of `body`, `max_height` tall at most, placed by `place` above everything else and
/// kept inside the window, out of the flow of the element it is in. The element it is returned
/// into must be `relative`.
fn float(
    palette: &Palette,
    place: Anchored,
    (max_height, body): (f32, Div),
    cx: &mut Context<Workbench>,
) -> Div {
    float_card(place, card(palette, max_height, body, cx))
}

fn float_card(place: Anchored, card: Stateful<Div>) -> Div {
    div().absolute().top_0().left_0().child(deferred(
        place
            .snap_to_window_with_margin(px(popup_fit::MARGIN))
            .child(card),
    ))
}

/// `anchor` on the other side of the element: the corner above for one below, and the reverse.
fn across(anchor: Anchor) -> Anchor {
    match anchor {
        Anchor::TopLeft => Anchor::BottomLeft,
        Anchor::TopRight => Anchor::BottomRight,
        Anchor::BottomLeft => Anchor::TopLeft,
        Anchor::BottomRight => Anchor::TopRight,
        other => other,
    }
}

/// `body` opened at a place in the window, as a context menu is: the pointer's. It opens below
/// the place, or above it when there is more room there.
pub fn popup_at(
    palette: &Palette,
    at: Point<Pixels>,
    body: Div,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let y = f32::from(at.y);
    let window_height = cx.default_global::<Frame>().window_height;
    let fit = popup_fit::fit(
        Want {
            prefer: Side::Below,
            offset: 0.0,
            height: layout::WORKSPACE_OVERFLOW_POPOVER_MAXIMUM_HEIGHT,
            gap: 0.0,
        },
        Some(Extent { top: y, bottom: y }),
        window_height.unwrap_or(f32::MAX),
    );
    let corner = match fit.side {
        Side::Below => Anchor::TopLeft,
        Side::Above => Anchor::BottomLeft,
    };
    float(
        palette,
        anchored().position(at).anchor(corner),
        (fit.max_height, body),
        cx,
    )
    .into_any_element()
}

/// The card of a menu: a flat floating surface of radius 12, padded so that its rows reach the
/// padding from its edge, as wide as its content from the least a menu is.
fn card_frame(palette: &Palette, max_height: f32, cx: &mut Context<Workbench>) -> Stateful<Div> {
    neo::floating(palette, Float::Menu, radius::CONTROL)
        .flex()
        .flex_col()
        .p(px(menu::PADDING))
        .min_w(px(menu::MIN_WIDTH))
        .ui()
        .text_size(px(type_scale::CAPTION))
        .text_color(rgb(palette.ink))
        // The Mac's popover height: a longer list scrolls inside the card, and the card snaps
        // into the window.
        .max_h(px(max_height))
        .id("menu")
        .overflow_y_scroll()
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss_menu(cx)))
}

fn card(
    palette: &Palette,
    max_height: f32,
    body: Div,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    card_frame(palette, max_height, cx).child(body)
}

/// The frame of a row of a menu: `height` tall, rounded, filled with the hover color under the
/// pointer and with nothing else; the chosen row is told apart by its weight and a check, never by
/// a fill. `enabled` false draws it dimmed and without hover or a pointer.
pub(super) fn row_frame(
    palette: &Palette,
    key: &str,
    (height, checked, enabled): (f32, bool, bool),
) -> Stateful<Div> {
    row()
        .id(id("menu-item", key))
        .h(px(height))
        .flex_none()
        .gap(px(space::X10))
        .px(px(space::X10))
        .rounded(px(menu::ROW_RADIUS))
        .ui()
        .text_size(px(type_scale::CAPTION))
        .chosen_weight(checked)
        .text_color(rgb(palette.ink))
        .when(enabled, |row| {
            row.cursor_pointer()
                .hover(|style| style.bg(rgb(palette.hover)))
        })
        .when(!enabled, |row| row.opacity(pane_interior::DISABLED_OPACITY))
}

/// [`row_frame`] for a row of several lines: as tall as they make it, and at least a row, with
/// its parts at the top. A row that cannot be picked is not dimmed: its lines say why, and they
/// are to be read.
pub(super) fn tall_row_frame(
    palette: &Palette,
    key: &str,
    (checked, enabled): (bool, bool),
) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT, checked, enabled))
        .h_auto()
        .min_h(px(menu::ROW_HEIGHT))
        .items_start()
        .py(px(space::X6))
        .when(!enabled, |row| row.opacity(1.0).cursor_default())
}

/// The slot at the trailing edge of a row of a list that has a check: the check in the accent
/// on the chosen row, empty on the others, so that the values line up.
pub(super) fn check_slot(palette: &Palette, checked: bool) -> Div {
    let slot = div().flex_none().size(px(menu::CHECK_SIZE));
    if checked {
        slot.child(icon(Icon::Check, menu::CHECK_SIZE, palette.accent))
    } else {
        slot
    }
}

/// The mark at the trailing edge of a row of a list that opens what it names.
pub(super) fn row_chevron(palette: &Palette) -> Svg {
    icon(
        Icon::ChevronRight,
        desktop::CHEVRON_GLYPH,
        palette.secondary,
    )
}

/// The label of a row: it takes the room that is left and is cut short when it does not fit.
pub(super) fn label_cell(label: SharedString) -> Div {
    div().flex_1().min_w_0().truncate().child(label)
}

/// The column the mark before a row's label is centered in.
fn mark_slot() -> Div {
    div()
        .w(px(menu::ICON_SIZE))
        .flex_none()
        .flex()
        .justify_center()
}

/// A row of one line with a mark before its label, when there is one; rows without keep the room.
/// One that is not `enabled` is drawn as off.
pub fn marked_item(
    palette: &Palette,
    key: &str,
    mark: Option<AnyElement>,
    (label, enabled): (impl Into<SharedString>, bool),
) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT, false, enabled))
        .child(mark_slot().children(mark))
        .child(label_cell(label.into()))
}

/// A row of a menu that does something when it is pressed.
pub fn item(palette: &Palette, key: &str, label: impl Into<SharedString>) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT, false, true)).child(label_cell(label.into()))
}

/// A row of a list of choices: the chosen one has a check at its trailing edge and every row keeps
/// the room for it, so that the values line up.
pub fn choice(
    palette: &Palette,
    key: &str,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT, checked, true))
        .child(label_cell(label.into()))
        .child(check_slot(palette, checked))
}

/// A row that runs a command, with its shortcut at the trailing edge. `enabled` false draws it
/// dimmed and without hover or a pointer.
pub fn command(
    palette: &Palette,
    key: &str,
    label: impl Into<SharedString>,
    shortcut: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT_COMMAND, false, enabled))
        .child(label_cell(label.into()))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.secondary))
                .text_size(px(type_scale::SMALL))
                .child(shortcut.into()),
        )
}

/// A row of the agent lists, as the Mac's picker draws it: a mark of how ready the agent is, its
/// name, and under it in small type how ready it is, so that two rows with the same name can be
/// told apart.
pub fn detail_item(
    palette: &Palette,
    key: &str,
    mark: AnyElement,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    (checked, enabled): (bool, bool),
) -> Stateful<Div> {
    row_frame(palette, key, (menu::ROW_HEIGHT_DETAIL, checked, enabled))
        .child(mark_slot().child(mark))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(label.into()))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(type_scale::CONTROL))
                        .text_color(rgb(palette.secondary))
                        .child(detail.into()),
                ),
        )
        .child(check_slot(palette, checked))
}

/// A small heading above a group of rows: sentence case, in the secondary ink.
pub fn heading(palette: &Palette, text: &str) -> Div {
    div()
        .px(px(space::X10))
        .pt(px(space::X8))
        .pb(px(space::X4))
        .ui_semibold(type_scale::SMALL)
        .text_color(rgb(palette.secondary))
        .child(text.to_owned())
}

/// A row that opens or closes the group under it: its name and the chevron of its state at the
/// trailing edge, down while the group is shown and right while it is folded.
pub fn disclosure(palette: &Palette, key: &str, text: &str, expanded: bool) -> Stateful<Div> {
    row_frame(
        palette,
        &format!("disclosure-{key}"),
        (menu::ROW_HEIGHT, false, true),
    )
    .child(label_cell(text.to_owned().into()))
    .child(icon(
        if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        menu::CHEVRON_SIZE,
        palette.muted,
    ))
}

/// A row of plain text that is not selectable.
pub fn note(palette: &Palette, text: impl Into<SharedString>) -> Div {
    div()
        .px(px(space::X10))
        .py(px(space::X6))
        .text_size(px(type_scale::CONTROL))
        .text_color(rgb(palette.secondary))
        .child(text.into())
}

/// Why a form cannot send `prompt`, when it is over the engine's limit.
pub fn prompt_note(palette: &Palette, prompt: &str) -> Option<Div> {
    let explanation = soyeht_client::new_agent::Blocker::PromptTooLong.explanation();
    (!soyeht_client::new_agent::prompt_fits(prompt)).then(|| note(palette, explanation))
}

/// Items in a column, two points apart, as wide as what holds them (a popover's content).
pub fn stack(items: Vec<AnyElement>) -> Div {
    column().gap(px(space::X2)).children(items)
}

/// Items in a column, two points apart, no wider than a menu is.
pub fn list(items: Vec<AnyElement>) -> Div {
    stack(items).max_w(px(menu::MAX_WIDTH - 2.0 * menu::PADDING))
}

/// Runs `on_pick` when the item is clicked, then closes nothing itself: the handler decides.
pub fn on_pick(
    item: Stateful<Div>,
    cx: &mut Context<Workbench>,
    handler: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    on_click(item, cx, move |this, _, cx| handler(this, cx))
}

/// [`on_pick`] for a row that has to know which click of a double click it got.
pub fn on_click(
    item: Stateful<Div>,
    cx: &mut Context<Workbench>,
    handler: impl Fn(&mut Workbench, &ClickEvent, &mut Context<Workbench>) + 'static,
) -> AnyElement {
    item.own_press()
        .on_click(cx.listener(move |this, click: &ClickEvent, _, cx| handler(this, click, cx)))
        .into_any_element()
}

/// The recent folders as rows, with the one at `chosen` marked; a row does `pick` with its path.
/// `key` names the rows among the window's.
pub fn folder_rows(
    (key, chosen): (&str, &str),
    palette: &Palette,
    folders: Vec<soyeht_client::state::RecentFolder>,
    cx: &mut Context<Workbench>,
    pick: fn(&mut Workbench, &str, &mut Context<Workbench>),
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if !folders.is_empty() {
        rows.push(heading(palette, "Recent folders").into_any_element());
    }
    for folder in folders {
        let path = folder.path.clone();
        let is_chosen = folder.path == chosen;
        rows.push(on_pick(
            detail_item(
                palette,
                &id(key, &folder.path),
                div().into_any_element(),
                folder.name,
                folder.path,
                (is_chosen, true),
            ),
            cx,
            move |this, cx| pick(this, &path, cx),
        ));
    }
    rows
}
