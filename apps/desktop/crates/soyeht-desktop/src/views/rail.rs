//! The rail down the left of the Mac window: the places, flat but for the selected one, which is
//! raised; then, grouped at the bottom, the usage rings with their percentages above settings.

use super::{
    ui::{column, corner_badge, hint, icon, id, tab_stop, working_dot},
    usage_ring,
};
use crate::{
    assets::Icon,
    destination::Destination,
    neo,
    open_menu::Menu,
    theme::{Palette, elevation, layout, pane_layout, radius, space},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder, px, rgb,
};

/// How far the shadow of the raised button reaches past it.
const SHADOW_REACH: f32 = elevation::RAIL.dark_offset + elevation::RAIL.dark_blur;

/// The list of the places, which scrolls in a window too short for all of them.
#[derive(Default)]
pub(crate) struct RailPlaces {
    scroll: ScrollHandle,
    /// The place last brought on screen, and the height the list had then.
    shown: Option<(Destination, Pixels)>,
}

impl RailPlaces {
    /// Scrolls to the selected place when it is a new one or the list has another height, as on
    /// the Mac. At any other time the list stays where the person scrolled it.
    fn reveal(&mut self, selected: Destination) {
        let now = (selected, self.scroll.bounds().size.height);
        if self.shown != Some(now) {
            self.shown = Some(now);
            if let Some(row) = Destination::ALL.iter().position(|place| *place == selected) {
                self.scroll.scroll_to_item(row);
            }
        }
    }
}

impl Workbench {
    pub(super) fn rail(&mut self, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        self.rail_places.reveal(self.destination);
        let reachable = self.rail_reachable();
        let places: Vec<AnyElement> = Destination::ALL
            .into_iter()
            .map(|place| {
                // The raised button's shadow reaches past it: each row keeps that room, or the
                // clip of the list cuts the shadow to a square.
                div()
                    .p(px(SHADOW_REACH))
                    .mb(px(space::X6 - 2.0 * SHADOW_REACH))
                    .child(rail_stop(
                        self.rail_button(place, palette, cx),
                        reachable,
                        palette,
                    ))
                    .into_any_element()
            })
            .collect();
        // A ring opens the usage of its provider, as on the Mac.
        let rings: Vec<AnyElement> = self
            .state
            .usage()
            .to_vec()
            .into_iter()
            .map(|reading| {
                let name = reading.provider.display_name();
                let provider = reading.provider.clone();
                let key = id("usage", name);
                let selector = key.clone();
                let ring = div()
                    .id(key)
                    .debug_selector(move || selector.to_string())
                    .rounded(px(radius::COMPACT))
                    .cursor_pointer()
                    .tooltip(hint(format!("{name} usage"), palette))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_usage(provider.clone(), cx)
                    }))
                    .child(usage_ring::ring(&reading, palette));
                rail_stop(ring, reachable, palette)
            })
            .collect();
        column()
            .w(px(layout::RAIL_WIDTH))
            .flex_none()
            .h_full()
            .items_center()
            .gap(px(space::X6))
            // The rail is as tall as the panes beside it, and its buttons sit inside that.
            .pt(px(pane_layout::SCREEN_PADDING
                + pane_layout::GRID_PADDING
                + space::X12
                - SHADOW_REACH))
            .pb(px(pane_layout::SCREEN_PADDING
                + pane_layout::GRID_PADDING
                + space::X12))
            .child(
                column()
                    .id("rail-places")
                    .debug_selector(|| "rail-places".into())
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .items_center()
                    .overflow_y_scroll()
                    .track_scroll(&self.rail_places.scroll)
                    .children(places),
            )
            // The rings are grouped at the bottom, above the gear.
            .child(
                column()
                    .flex_none()
                    .items_center()
                    .gap(px(space::X6))
                    .children(rings),
            )
            .child(rail_stop(
                self.settings_button(palette, cx),
                reachable,
                palette,
            ))
    }

    fn rail_button(
        &self,
        place: Destination,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.destination == place;
        // The agents' button carries what needs the person: a badge with the requests waiting,
        // else a dot while an agent works.
        let agents = place == Destination::Agents;
        let waiting = if agents {
            self.state.waiting_requests(None)
        } else {
            0
        };
        let working = agents && self.state.has_working_agent(None);
        rail_slot(id("rail", place.label()), selected, palette)
            .relative()
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.select_destination(place, cx)),
            )
            .tooltip(hint(place.label(), palette))
            .child(icon(
                place.icon(),
                crate::theme::glyph::RAIL,
                if selected {
                    palette.ink
                } else {
                    palette.secondary
                },
            ))
            .when(waiting > 0, |button| {
                button.child(corner_badge(waiting, palette))
            })
            .when(waiting == 0 && working, |button| {
                button.child(corner_dot(palette))
            })
    }

    fn settings_button(&self, palette: &'static Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = self.menus.is_open(&Menu::Settings);
        rail_slot("rail-settings".into(), open, palette)
            .relative()
            // The tooltip of a button whose menu is open stays under the menu's rows: no tooltip then.
            .when(!open, |button| button.tooltip(hint("Settings", palette)))
            .on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_menu(Menu::Settings, cx)),
            )
            .child(icon(
                Icon::Settings,
                crate::theme::glyph::RAIL,
                if open {
                    palette.accent
                } else {
                    palette.secondary
                },
            ))
            // A newer Soyeht is published (ADR 0122): the dot of a working agent, in the same
            // corner. Preferences, under Setup, say which and offer the download.
            .when(
                self.updates.offer().is_some() && self.machines.in_view_is_local(),
                |button| button.child(corner_dot(palette)),
            )
    }
}

/// Makes a rail control a Tab stop in group 1 only while the rail is reachable.
fn rail_stop(el: Stateful<Div>, reachable: bool, palette: &Palette) -> AnyElement {
    tab_stop(el, reachable, palette)
        .when(reachable, |el| el.tab_index(1))
        .into_any_element()
}

/// The accent dot in the top right corner of a rail button.
fn corner_dot(palette: &Palette) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .p(px(space::X2))
        .child(working_dot(palette))
}

/// A square button of the rail: the selected one is raised (`elevation::RAIL`, the only raised
/// surface of the chrome besides the pane shell), the others sit flat on the window and take the
/// hover color under the pointer.
fn rail_slot(key: SharedString, selected: bool, palette: &Palette) -> Stateful<Div> {
    let selector = key.clone();
    div()
        .id(key)
        .debug_selector(move || selector.to_string())
        .size(px(layout::RAIL_BUTTON_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::COMPACT))
        .cursor_pointer()
        .when(selected, |button| {
            button
                .bg(rgb(palette.face))
                .shadow(neo::raised_shadows(palette, elevation::RAIL))
        })
        .when(!selected, |button| {
            button.hover(|style| style.bg(rgb(palette.hover)))
        })
}
