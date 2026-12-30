//! The composer of the approved frames: one flat card with the message line on top and one row
//! of controls under it: "+", the harness, model, effort and permission chips, the context ring,
//! the mic and a round send button (stop while the agent runs).

use super::{
    agent::notice_line,
    attachments::chip_view,
    chip_menu::toggles_menu,
    menus,
    ui::{
        OwnPress, PaneScroll, Typeface, chip_chevron, chip_label, column, hint, icon, id, logo,
        row, sideways_scroller,
    },
    usage_ring::ring_canvas,
};
use crate::{
    assets::{self, Icon},
    open_menu::Menu,
    theme::{Palette, composer, desktop, layout, pane_interior, pane_layout},
    workbench::Workbench,
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    div, prelude::FluentBuilder, px, rgb,
};
use soyeht_client::{
    agent::{Action, Controls, Menu as ConfigMenu, model_label},
    attachments::{Chip, Staged},
    composer::can_send,
    harness_picker,
    switch::{self, Phase},
};
use soyeht_protocol::{Pane, client_policy};

/// Greatest number of lines shown in the agent composer before it scrolls, matching the Mac
/// client's `.lineLimit(1...6)`.
const MAX_COMPOSER_LINES: f32 = 6.0;

fn composer_max_height() -> f32 {
    (MAX_COMPOSER_LINES * pane_interior::BODY_POINT_SIZE * desktop::LINE_HEIGHT_UI).ceil()
}

impl Workbench {
    pub(super) fn composer(
        &mut self,
        pane: &Pane,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane.pane_id.clone();
        let field = self.composer_field(&pane_id, cx);
        let context = self
            .state
            .agent(&pane_id)
            .and_then(|view| view.context_fraction());
        let connected = self.state.connection == soyeht_client::Connection::Connected;
        let harness_name = pane
            .agent
            .as_ref()
            .and_then(|agent| self.state.harness_name(&agent.harness))
            .map(str::to_owned);
        let has_draft = !field.read(cx).draft().is_blank();
        let preparing = self.staged(&pane_id).is_some_and(Staged::is_preparing);
        let switching = self.state.switch_status(&pane_id);
        let controls = Controls::new(
            pane,
            context,
            harness_name.as_deref(),
            can_send(has_draft, preparing),
            connected,
        )
        .map(|controls| controls.during_switch(switching.as_ref()));
        let placeholder = controls.as_ref().map_or_else(
            || "Starting the agent\u{2026}".to_owned(),
            |c| c.placeholder.clone(),
        );
        let scroll = field.update(cx, |field, _| {
            field.style(palette, &placeholder);
            field.set_submit_blocked(preparing);
            field.scroll_handle()
        });
        let focus_id = pane_id.clone();
        let rows = self.slash_rows(&pane_id, cx);
        field.update(cx, |field, _| field.complete_with_list(!rows.is_empty()));
        let slash_list = self.slash_list(&rows, palette, &pane_id, cx);
        let attachments = self.attachment_row(&pane_id, palette, cx);

        let controls_row = match &controls {
            Some(controls) => self.control_row(pane, controls, palette, cx),
            None => row().into_any_element(),
        };
        card_frame(palette)
            .relative()
            .mx(px(pane_interior::CARD_PADDING))
            .mb(px(pane_interior::CARD_VERTICAL_PADDING))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.focus_input(&focus_id, window, cx)),
            )
            .children(attachments)
            .child(
                div()
                    .id(id("composer-scroll", &pane_id))
                    .max_h(px(composer_max_height()))
                    .pane_scroll_y()
                    .track_scroll(&scroll)
                    .child(field),
            )
            .child(controls_row)
            .children(slash_list)
            .into_any_element()
    }

    /// The attachment chips above the message line, a plain line while files are being prepared,
    /// and the latest refusal; nothing while there is none.
    fn attachment_row(
        &mut self,
        pane_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let staged = self.staged(pane_id).filter(|staged| staged.is_shown())?;
        let preparing = staged.is_preparing();
        let chips: Vec<Chip> = staged.items().iter().map(Chip::of_draft).collect();
        let notice = staged.notice().map(str::to_owned);
        let strip = (!chips.is_empty()).then(|| {
            let chips = chips.iter().map(|chip| {
                let (pane_id, chip_id) = (pane_id.to_owned(), chip.id.clone());
                let remove = row()
                    .id(id("attachment-remove", &chip.id))
                    .flex_none()
                    .cursor_pointer()
                    .own_press()
                    .tooltip(hint(format!("Remove {}", chip.name), palette))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.remove_attachment(&pane_id, &chip_id, cx)
                    }))
                    .child(icon(Icon::Close, desktop::INLINE_GLYPH, palette.muted));
                chip_view(chip, palette).child(remove).into_any_element()
            });
            let row = row()
                .flex_none()
                .gap(px(pane_interior::COMPACT_SPACING))
                .children(chips);
            let scroll = self.attachment_scroll(pane_id);
            sideways_scroller(id("composer-attachments", pane_id), &scroll, row, palette)
                .flex_none()
        });
        let adding = preparing.then(|| {
            div()
                .text_size(px(pane_interior::CAPTION_POINT_SIZE))
                .text_color(rgb(palette.secondary))
                .child("Adding files\u{2026}")
        });
        Some(
            column()
                .gap(px(pane_interior::COMPACT_SPACING))
                .children(strip)
                .children(adding)
                .children(notice.map(|text| notice_line(&text, palette)))
                .into_any_element(),
        )
    }

    /// Whether the model, effort and permission menus of the pane take a click: the engine is
    /// connected, is not switching the pane's agent, and no change of configuration is waiting
    /// for the harness. The composer's chips
    /// and the header's mode chip share this rule, so a second request is never sent while one
    /// is pending.
    pub(super) fn config_enabled(&self, pane: &Pane) -> bool {
        self.state.connection == soyeht_client::Connection::Connected
            && !self.state.is_switching(&pane.pane_id)
            && !pane
                .agent
                .as_ref()
                .is_some_and(|agent| agent.operation.is_some())
    }

    fn control_row(
        &mut self,
        pane: &Pane,
        controls: &Controls,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane.pane_id.clone();
        let connected = self.state.connection == soyeht_client::Connection::Connected;
        let enabled = self.config_enabled(pane);

        let mut chips: Vec<AnyElement> = Vec::new();
        chips.push(self.harness_chip(pane, connected, palette, cx));
        if let Some(menu) = &controls.model {
            // The model is named without the provider that lists it: "Big Pickle", not
            // "OpenCode/Big Pickle".
            let label = model_label(menu.label()).to_owned();
            chips.push(self.config_chip(&pane_id, (menu, &label), None, enabled, palette, cx));
        }
        if let Some(menu) = &controls.effort {
            chips.push(self.config_chip(
                &pane_id,
                (menu, menu.label()),
                None,
                enabled,
                palette,
                cx,
            ));
        }
        if let Some(menu) = &controls.permission {
            chips.push(self.config_chip(
                &pane_id,
                (menu, menu.label()),
                Some(Icon::Shield),
                enabled,
                palette,
                cx,
            ));
        }

        let notice_for = |button: &'static str| Menu::Notice {
            pane_id: pane_id.clone(),
            button,
        };
        row()
            .gap(px(composer::CONTROL_SPACING))
            .child(self.attach_button(&pane_id, palette, cx))
            // As on the Mac, the chips keep their size and the strip scrolls sideways when the
            // pane is too narrow for all of them. A fade at an end that hides more says so, and
            // the wheel moves the strip only sideways.
            .child(chip_strip(
                &self.chip_scroll(&pane_id),
                &pane_id,
                chips,
                palette,
            ))
            .child(context_gauge(controls, palette))
            .child(self.round_button(
                "mic",
                Icon::Mic,
                super::ui::not_available("Dictation"),
                notice_for("mic"),
                palette,
                cx,
            ))
            .child(self.send_button(&pane_id, controls.action, palette, cx))
            .into_any_element()
    }

    /// The "+" of the control row: the file picker.
    fn attach_button(
        &mut self,
        pane_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane_id.to_owned();
        div()
            .relative()
            .flex_none()
            .child(
                round_frame("attach", Icon::Plus, false, palette)
                    .tooltip(hint("Attach files", palette))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.pick_attachments(&pane_id, cx)
                    })),
            )
            .into_any_element()
    }

    /// A round 28-point icon button of the control row. The desktop client does not serve what
    /// it stands for yet, so a click says so beside the button.
    fn round_button(
        &mut self,
        name: &'static str,
        glyph: Icon,
        message: String,
        menu: Menu,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.menus.is_open(&menu);
        let toggled = menu.clone();
        div()
            .relative()
            .flex_none()
            .child(
                round_frame(name, glyph, false, palette).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| this.toggle_menu(toggled.clone(), cx),
                )),
            )
            .when(open, |slot| {
                slot.child(menus::popup(
                    palette,
                    Anchor::BottomLeft,
                    (0.0, -desktop::POPUP_GAP),
                    menus::note(palette, message),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn send_button(
        &mut self,
        pane_id: &str,
        action: Action,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane_id.to_owned();
        let (stopping, enabled) = match action {
            Action::Send { enabled } => (false, enabled),
            Action::Stop { enabled } => (true, enabled),
        };
        // The secondary button races the prompt on several harnesses, as the Mac's menu of this
        // button does (contract 30).
        let race = Menu::Race(pane_id.clone());
        let racing = (!stopping && enabled).then(|| race.clone());
        let can_race = racing.is_some();
        let popup = self
            .menus
            .is_open(&race)
            .then(|| super::race_popover::popover(self, &pane_id, palette, cx));
        div()
            .relative()
            .flex_none()
            .child(
                ink_button(id("composer-send", &pane_id), enabled, palette)
                    .own_press()
                    .on_click(cx.listener({
                        let pane_id = pane_id.clone();
                        move |this, _: &ClickEvent, _, cx| {
                            if enabled {
                                if stopping {
                                    this.cancel_turn(&pane_id);
                                } else {
                                    this.submit_prompt(&pane_id, cx);
                                }
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(menu) = racing.clone() {
                                this.toggle_menu(menu, cx);
                            }
                        }),
                    )
                    .when(can_race, |button| {
                        button.tooltip(hint("Right-click to race this prompt", palette))
                    })
                    .child(if stopping {
                        div()
                            .size(px(composer::STOP_SIZE))
                            .rounded(px(composer::STOP_RADIUS))
                            .bg(rgb(palette.face))
                            .into_any_element()
                    } else {
                        icon(Icon::ArrowUp, desktop::COMPOSER_GLYPH, palette.face)
                            .into_any_element()
                    }),
            )
            .children(popup.map(|body| {
                menus::popup(
                    palette,
                    Anchor::BottomRight,
                    (composer::SEND_WIDTH, -desktop::POPUP_GAP),
                    body,
                    cx,
                )
            }))
            .into_any_element()
    }

    /// The harness chip: the harness the pane runs, or the one it is switching to while a switch
    /// runs. It opens the switch popover.
    fn harness_chip(
        &mut self,
        pane: &Pane,
        connected: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane_id = pane.pane_id.as_str();
        let current = pane
            .agent
            .as_ref()
            .map_or("", |agent| agent.harness.as_str());
        let view = self.state.agent(pane_id);
        let switching = view
            .and_then(|view| view.harness_switch.as_ref())
            .filter(|switch| switch.phase == Phase::Switching)
            .map(|switch| switch.to.clone());
        let (label, _) = harness_picker::chip_title(
            self.state.harnesses(),
            current,
            switching.as_deref(),
            Some(&pane.name),
        );
        let enabled = switch::can_switch(
            connected,
            pane.agent.as_ref(),
            view.and_then(|view| view.harness_switch.as_ref()),
        );
        let menu = Menu::Harness(pane_id.to_owned());
        let open = self.menus.is_open(&menu);
        let mark = assets::logo_path(switching.as_deref().unwrap_or(current))
            .map(|path| logo(path, composer::HARNESS_LOGO_SIZE, palette.ink).into_any_element());
        let popover = open.then(|| {
            (
                self.switch_popover(pane, palette, cx),
                desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
            )
        });
        ControlChip {
            key: id("harness-chip", pane_id),
            label: &label,
            emphasized: true,
            leading: mark,
            enabled,
            menu,
            popup: popover,
        }
        .build(palette, cx)
    }

    fn config_chip(
        &mut self,
        pane_id: &str,
        (menu, label): (&ConfigMenu, &str),
        leading: Option<Icon>,
        enabled: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open_menu = Menu::Config {
            pane_id: pane_id.to_owned(),
            config_id: menu.config_id.clone(),
        };
        let open = self.popup_open(&open_menu, enabled, cx);
        let choices: Vec<(String, String, bool)> = menu
            .choices
            .iter()
            .map(|(value, name)| {
                (
                    value.clone(),
                    name.clone(),
                    menu.full_access.contains(value),
                )
            })
            .collect();
        let rows = config_rows(
            pane_id,
            &menu.config_id,
            &choices,
            menu.current.as_deref(),
            palette,
            cx,
        );
        ControlChip {
            key: id("config-chip", &format!("{pane_id}-{}", menu.config_id)),
            label,
            emphasized: false,
            leading: leading.map(|glyph| {
                icon(glyph, composer::SHIELD_SIZE, palette.secondary).into_any_element()
            }),
            enabled,
            menu: open_menu,
            popup: open.then(|| {
                (
                    menus::list(rows),
                    layout::WORKSPACE_OVERFLOW_POPOVER_MAXIMUM_HEIGHT,
                )
            }),
        }
        .build(palette, cx)
    }

    /// Whether `menu` draws its popup; closes it when its control is disabled so it does not stay
    /// open behind and return on its own once enabled again.
    pub(super) fn popup_open(&mut self, menu: &Menu, on: bool, cx: &mut Context<Self>) -> bool {
        if !self.menus.is_open(menu) {
            return false;
        }
        if !on {
            self.close_menu(cx);
            return false;
        }
        true
    }
}

/// The rows of a menu of the harness's own choices `(value, name, approves every action)`: the
/// current one is checked, and a choice that approves every action without asking is in the warning
/// role, as the header's chip is (contract 25). The composer's chips and the header's mode chip
/// draw their menus from this.
pub(super) fn config_rows(
    pane_id: &str,
    config_id: &str,
    choices: &[(String, String, bool)],
    current: Option<&str>,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    choices
        .iter()
        .map(|(value, name, full_access)| {
            let (pane_id, config_id, picked) =
                (pane_id.to_owned(), config_id.to_owned(), value.clone());
            let checked = current == Some(value.as_str());
            let item = menus::choice(palette, value, name.clone(), checked);
            let item = if *full_access {
                item.text_color(rgb(palette.warning()))
            } else {
                item
            };
            menus::on_pick(item, cx, move |this, cx| {
                if checked {
                    this.close_menu(cx);
                } else {
                    this.set_config(&pane_id, &config_id, &picked, cx);
                }
            })
        })
        .collect()
}

/// The frame of a round 28-point icon button of the control row: a click does what its caller
/// says.
/// `lit` fills it with the accent: the control is on.
pub(super) fn round_frame(
    name: &str,
    glyph: Icon,
    lit: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    row()
        .id(id("composer", name))
        .size(px(composer::CONTROL_HEIGHT))
        // Round whatever the row around it has room for.
        .flex_none()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .when(lit, |frame| frame.bg(rgb(palette.accent)))
        .when(!lit, |frame| {
            frame.hover(|style| style.bg(rgb(palette.hover)))
        })
        .own_press()
        .child(icon(
            glyph,
            desktop::COMPOSER_GLYPH,
            if lit { palette.face } else { palette.secondary },
        ))
}

/// The flat card of the composer: the message line over the row of controls.
pub(super) fn card_frame(palette: &Palette) -> Div {
    column()
        .flex_none()
        .px(px(pane_interior::CARD_PADDING))
        .py(px(pane_interior::CARD_VERTICAL_PADDING))
        .gap(px(composer::ROW_SPACING))
        .rounded(px(pane_interior::COMPOSER_RADIUS))
        .bg(rgb(palette.canvas))
        .text_size(px(pane_interior::BODY_POINT_SIZE))
}

/// The round ink button at the end of the control row, which sends. It shows a pointer and
/// presses while `enabled`; what a click does is the caller's.
pub(super) fn ink_button(
    key: impl Into<gpui::ElementId>,
    enabled: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    row()
        .id(key)
        .w(px(composer::SEND_WIDTH))
        .h(px(composer::CONTROL_HEIGHT))
        .flex_none()
        .justify_center()
        .rounded_full()
        .bg(rgb(palette.ink))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
        })
}

/// A borderless chip of the control row: an optional mark, the label and a chevron.
pub(super) struct ControlChip<'a> {
    pub key: SharedString,
    pub label: &'a str,
    pub emphasized: bool,
    pub leading: Option<AnyElement>,
    pub enabled: bool,
    /// The menu a click opens.
    pub menu: Menu,
    /// What the open menu shows, and the most it may be tall.
    pub popup: Option<(Div, f32)>,
}

impl ControlChip<'_> {
    pub(super) fn build(
        self,
        palette: &'static Palette,
        cx: &mut Context<Workbench>,
    ) -> AnyElement {
        let Self {
            key,
            label,
            emphasized,
            leading,
            enabled,
            menu,
            popup,
        } = self;
        let frame = row()
            .id(key)
            .min_w_0()
            .h(px(composer::CONTROL_HEIGHT))
            .px(px(composer::CHIP_HORIZONTAL_PADDING))
            .gap(px(composer::CHIP_SPACING))
            .rounded_full()
            .text_size(px(pane_interior::CAPTION_POINT_SIZE))
            .font_weight(if emphasized {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(rgb(if emphasized {
                palette.ink
            } else {
                palette.secondary
            }));
        div()
            .relative()
            .flex_none()
            .child(
                toggles_menu(frame, enabled, palette, menu, cx)
                    .children(leading)
                    .child(chip_label(label))
                    .child(chip_chevron(palette)),
            )
            .children(popup.map(|(body, max_height)| {
                menus::popup_up_to(
                    palette,
                    Anchor::BottomLeft,
                    (0.0, -desktop::POPUP_GAP),
                    max_height,
                    body,
                    cx,
                )
            }))
            .into_any_element()
    }
}

/// The chips in a strip that scrolls sideways when the pane is too narrow for them all.
fn chip_strip(
    scroll: &ScrollHandle,
    pane_id: &str,
    chips: Vec<AnyElement>,
    palette: &Palette,
) -> AnyElement {
    let row = row()
        .flex_none()
        .gap(px(composer::CONTROL_SPACING))
        .children(chips);
    sideways_scroller(id("composer-chips", pane_id), scroll, row, palette)
        .h(px(composer::CONTROL_HEIGHT))
        .into_any_element()
}

/// The narrowest a pane is drawn: the composer's controls (attach, a harness chip showing a
/// short name, the context gauge, the mic and send) side by side, inside the card, the
/// composer's own padding and the pane's inset. Below that the controls would not fit even
/// with the model, effort and permission chips scrolled out of sight. The widths are the
/// composer's design tokens; the label and the percentage are estimated at the width of a
/// character of the tab caption, as the Mac sizes its floor from characters of the agent font.
pub fn minimum_pane_width() -> f32 {
    let character = desktop::TAB_CHARACTER_WIDTH;
    let harness_chip = 2.0 * composer::CHIP_HORIZONTAL_PADDING
        + composer::HARNESS_LOGO_SIZE
        + 2.0 * composer::CHIP_SPACING
        + desktop::PANE_FLOOR_LABEL_CHARACTERS * character
        + desktop::CHEVRON_GLYPH;
    let gauge = composer::RING_DIAMETER
        + composer::CONTEXT_SPACING
        + 4.0 * character
        + 2.0 * composer::CONTEXT_HORIZONTAL_PADDING;
    let controls = [
        composer::CONTROL_HEIGHT,
        harness_chip,
        gauge,
        composer::CONTROL_HEIGHT,
        composer::SEND_WIDTH,
    ];
    let row =
        controls.iter().sum::<f32>() + (controls.len() - 1) as f32 * composer::CONTROL_SPACING;
    // The composer card sits inside the pane's body with its own margin and padding.
    let card = 4.0 * pane_interior::CARD_PADDING;
    row + card + 2.0 * pane_layout::PANE_CARD_INSET
}

/// The context ring and its percentage; empty until the harness reports its context use.
fn context_gauge(controls: &Controls, palette: &Palette) -> AnyElement {
    let used = controls.context.unwrap_or(0.0);
    let color = if used > client_policy::CONTEXT_BAND_DANGER_ABOVE {
        palette.danger()
    } else if used > client_policy::CONTEXT_BAND_WARNING_ABOVE {
        palette.warning()
    } else {
        palette.secondary
    };
    row()
        .flex_none()
        .gap(px(composer::CONTEXT_SPACING))
        .px(px(composer::CONTEXT_HORIZONTAL_PADDING))
        .child(
            div()
                .relative()
                .size(px(composer::RING_DIAMETER))
                .flex_none()
                .child(ring_canvas(
                    controls
                        .context
                        .map(|fraction| (fraction, rgb(color).into())),
                    Some(rgb(palette.well).into()),
                    composer::RING_DIAMETER,
                    composer::RING_LINE_WIDTH,
                )),
        )
        .child(
            div()
                .mono()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(pane_interior::MONO_SMALL_POINT_SIZE))
                .text_color(rgb(color))
                .child(SharedString::from(controls.context_label())),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_floor_holds_every_fixed_control_and_the_card_around_them() {
        let floor = minimum_pane_width();
        let fixed = 2.0 * composer::CONTROL_HEIGHT + composer::SEND_WIDTH;
        let card = 4.0 * pane_interior::CARD_PADDING + 2.0 * pane_layout::PANE_CARD_INSET;
        assert!(floor > fixed + card, "{floor}");
    }

    /// The composer this client draws sets the agent's floor when it is wider than the width the
    /// Mac gives the agent (`kindFloors` of `pane-layout.json`), and stays inside the range the
    /// vector holds for it, so the two clients' agent panes differ by no more than that range.
    #[test]
    fn the_composer_floor_stays_in_the_range_the_vector_holds_for_the_agent() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../contracts/vectors/pane-layout.json");
        let held: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let held = &held["kindFloors"];
        let bound = |key: &str| held["desktopAgentWidth"][key].as_f64().unwrap() as f32;
        let (minimum, maximum) = (bound("minimum"), bound("maximum"));
        let floor = minimum_pane_width();
        assert!((minimum..maximum).contains(&floor), "{floor}");
        let mac = held["surfaces"]["agent"][0].as_f64().unwrap() as f32;
        assert!((minimum..maximum).contains(&mac), "{mac}");
    }

    #[gpui::test]
    fn a_menu_closes_with_its_control_and_does_not_come_back(cx: &mut gpui::TestAppContext) {
        use crate::workbench::machines::testing;

        let workbench = testing::agent_window(cx);
        workbench.update(cx, |this, cx| {
            let config = Menu::Config {
                pane_id: "t".into(),
                config_id: "model".into(),
            };
            this.toggle_menu(config.clone(), cx);
            assert!(this.popup_open(&config, true, cx));
            assert!(!this.popup_open(&config, false, cx));
            assert!(!this.menus.is_open(&config));
            assert!(!this.popup_open(&config, true, cx));
        });
    }
}
