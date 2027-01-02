//! A web pane's body: the controls over the page (back, forward, reload and the address) and the
//! page itself, which the system's web view draws (ADR 0110).

use super::{
    prelude::*,
    ui::{control_band, icon_button, pressable},
};
use crate::{
    composer_field::{ComposerEvent, new_field},
    open_menu::Menu,
    popup_fit,
    theme::{Palette, desktop, layout, menu, radius, space, type_scale},
    web_surface::{WebSurfaceEvent, new_surface},
};
use gpui::{Anchor, KeyDownEvent};
use soyeht_client::{
    machines,
    web_host::{Badge, PersonInput},
};
use soyeht_protocol::WebNavigationAction;
use soyeht_webview::Error;

/// What the pane says when there is no web view to draw it.
fn unavailable_message(error: &Error) -> String {
    match error {
        Error::Unsupported => super::ui::not_available("Web panes"),
        Error::Unavailable(why) => format!("Web panes are not available here: {why}."),
        other => format!("Web panes are not available here. {other}."),
    }
}

/// The words that say an agent drives the page: flat, in the control band, since the page may be
/// a window of its own that nothing of this one can be drawn over.
fn agent_driving(words: String, palette: &Palette) -> AnyElement {
    row()
        .flex_none()
        .h(px(layout::SEARCH_FIELD_HEIGHT))
        .gap(px(space::X6))
        .text_size(px(type_scale::SMALL))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(palette.accent))
        .child(icon(Icon::Compass, desktop::INLINE_GLYPH, palette.accent))
        .child(words)
        .into_any_element()
}

/// What a web pane shows before it has a page: the one thing to do.
fn blank_page(palette: &'static Palette) -> AnyElement {
    super::ui::empty_state(
        palette,
        Some(Icon::Globe),
        "Enter an address to begin",
        Some("Your own login stays in this pane.".into()),
    )
    .into_any_element()
}

/// What stands where a page would be, with the one button that brings a page.
fn page_to_open(
    (heading, detail): (&'static str, &'static str),
    (id, label): (gpui::SharedString, &'static str),
    enabled: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    open: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> gpui::Div {
    let button = super::cards::button(id, super::cards::Role::Primary, label, palette);
    super::ui::empty_state(palette, Some(Icon::Globe), heading, Some(detail.into()))
        .child(pressable(button, enabled, cx, open))
}

/// Whether the pane should draw the web surface instead of the blank or crashed state.
fn shows_surface(state: &soyeht_webview::PageState, crashed: bool) -> bool {
    !crashed && (state.loading || !Workbench::is_blank_url(&state.url))
}

/// Whether the pane has a loaded or non-blank address that can be reloaded.
fn can_reload(state: &soyeht_webview::PageState) -> bool {
    !Workbench::is_blank_url(&state.url)
}

impl Workbench {
    /// Why a web pane cannot be shown on this machine, if at all.
    fn web_refusal(
        &self,
        machine: Option<&soyeht_client::machines::MachineId>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        if let Some(words) = machines::web_pane_refusal(machine) {
            return Some(
                div()
                    .flex_1()
                    .flex()
                    .debug_selector(|| "web-pane-refusal".to_owned())
                    .child(super::pane::notice_body(palette, words))
                    .into_any_element(),
            );
        }
        let Some(registry) = &self.web else {
            return Some(super::pane::notice_body(
                palette,
                &super::ui::not_available("Web panes"),
            ));
        };
        registry
            .unavailable()
            .map(|error| super::pane::notice_body(palette, &unavailable_message(&error)))
    }

    pub(super) fn web_body(
        &mut self,
        pane_id: &str,
        colors: &'static Palette,
        context: &mut Context<Self>,
    ) -> AnyElement {
        let (palette, cx) = (colors, context);
        // Another machine's web pane is drawn by the app there, never by a page of this computer.
        let machine = self.state.pane(pane_id).map(|_| self.machines.in_view());
        if let Some(notice) = self.web_refusal(machine, palette) {
            return notice;
        }
        let Some(page) = self.web.as_ref().and_then(|registry| registry.get(pane_id)) else {
            return super::pane::notice_body(palette, "Opening the page\u{2026}");
        };
        let pane_id = pane_id.to_owned();
        let state = page.state();
        let crashed = page.crashed();
        let show_surface = shows_surface(&state, crashed);
        if show_surface {
            self.web_shown.insert(pane_id.clone());
        }
        let (surface, field) = self.web_widgets(&pane_id, &page, palette, cx);
        if crashed && let Some(surface) = &surface {
            surface.update(cx, |surface, _| surface.reset_focus());
        }
        let menu_open = self.menus.is_open(&Menu::WebOption(pane_id.clone()));
        if !menu_open
            && let Some(surface) = &surface
            && surface.read(cx).option_menu().is_some()
        {
            surface.update(cx, |surface, cx| surface.dismiss_option_menu(cx));
        }
        let option_menu = menu_open
            .then(|| self.web_option_menu(&pane_id, surface.as_ref(), palette, cx))
            .flatten();
        let badge = self
            .state
            .web_badge(&pane_id, page.control().person_has_control(), &state.url);
        let band = Self::web_controls(&pane_id, &page, &state, badge, field, palette, cx);
        // What an agent asks about the signed-in session of this site waits above the page.
        let question = self
            .state
            .web_permission(&pane_id)
            .cloned()
            .map(|request| super::permission::card(self, &request, cx));
        // A page with nothing to show is not drawn: the web view's blank sheet is white, and the
        // pane says what to do instead, in the palette.
        column()
            .flex_1()
            .min_h_0()
            .child(band)
            .children(question)
            .child(if crashed {
                let owner = pane_id.clone();
                page_to_open(
                    (
                        "This page stopped responding",
                        "Reload the page to open it again.",
                    ),
                    (super::ui::id("web-reload-crashed", &pane_id), "Reload"),
                    true,
                    palette,
                    cx,
                    move |this, cx| this.web_step(&owner, WebNavigationAction::Reload, cx),
                )
                .min_h_0()
                .overflow_hidden()
                .into_any_element()
            } else if !show_surface {
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(blank_page(palette))
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .children(surface)
                    .children(option_menu)
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl Workbench {
    /// The address line of a pane, made when it is first drawn or first takes the keyboard.
    pub(crate) fn web_address_field(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<crate::composer_field::ComposerField> {
        if let Some(field) = self.panes.of(pane_id).web.address.clone() {
            return field;
        }
        let field = new_field(self.theme.palette(), cx);
        let owner = pane_id.to_owned();
        cx.subscribe(&field, move |this, field, event: &ComposerEvent, cx| {
            if *event == ComposerEvent::Submit {
                let typed = field.read(cx).draft().text().replace(['\n', '\r'], "");
                let page = this.web.as_ref().and_then(|web| web.get(&owner));
                if typed.trim().is_empty() {
                    if let Some(page) = page {
                        let url = page.state().url;
                        page.revert_address(&url);
                        field.update(cx, |field, cx| field.replace(&url, cx));
                        this.panes.of(&owner).web.shown = url;
                    }
                    this.focus_request = Some(owner.clone());
                    return;
                }
                // What the person typed stays shown until the new navigation begins so stale
                // updates from the previous page cannot overwrite it.
                if let Some(page) = page {
                    page.submit_address();
                }
                this.panes.of(&owner).web.shown.clone_from(&typed);
                this.web_go(&owner, &typed, cx);
                this.focus_request = Some(owner.clone());
            }
        })
        .detach();
        self.panes.of(pane_id).web.address = Some(field.clone());
        field
    }

    /// The page's surface and the address line of a pane, made when it first needs them and styled
    /// with the palette.
    fn web_widgets(
        &mut self,
        pane_id: &str,
        page: &std::sync::Arc<crate::web_page::WebPage>,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> (
        Option<gpui::Entity<crate::web_surface::WebSurface>>,
        Option<gpui::Entity<crate::composer_field::ComposerField>>,
    ) {
        let pane_id = pane_id.to_owned();
        if self.panes.of(&pane_id).web.surface.is_none() {
            let surface = new_surface(page.clone(), palette, cx);
            cx.subscribe(&surface, |_, _, _: &WebSurfaceEvent, cx| cx.notify())
                .detach();
            self.panes.of(&pane_id).web.surface = Some(surface);
        }
        let field = self.web_address_field(&pane_id, cx);
        let surface = self.panes.of(&pane_id).web.surface.clone();
        let covered = self.web_covered();
        if let Some(surface) = &surface {
            surface.update(cx, |surface, _| {
                surface.style(palette);
                surface.cover(covered);
            });
        }
        field.update(cx, |field, _| field.style(palette, "Enter an address"));
        (surface, Some(field))
    }

    /// Back, forward and reload, the address line, and who drives the pane: the hand-back button
    /// while a person has it, the words while an agent does.
    fn web_controls(
        pane_id: &str,
        page: &std::sync::Arc<crate::web_page::WebPage>,
        state: &soyeht_webview::PageState,
        badge: Badge,
        field: Option<gpui::Entity<crate::composer_field::ComposerField>>,
        colors: &'static Palette,
        context: &mut Context<Self>,
    ) -> AnyElement {
        let (pane_id, palette, cx) = (pane_id.to_owned(), colors, context);
        let steps = [
            (
                Icon::ChevronLeft,
                "Back",
                state.can_go_back,
                WebNavigationAction::Back,
            ),
            (
                Icon::ChevronRight,
                "Forward",
                state.can_go_forward,
                WebNavigationAction::Forward,
            ),
            (
                Icon::Refresh,
                "Reload",
                can_reload(state),
                WebNavigationAction::Reload,
            ),
        ]
        .map(|(glyph, tip, enabled, action)| {
            let owner = pane_id.clone();
            pressable(
                icon_button(
                    super::ui::id(tip, &pane_id),
                    glyph,
                    palette.secondary,
                    tip,
                    palette,
                )
                .size(px(layout::SEARCH_FIELD_HEIGHT))
                .justify_center(),
                enabled,
                cx,
                move |this, cx| this.web_step(&owner, action.clone(), cx),
            )
        });
        // The address keeps a width it can be read in; the badge goes under it when a narrow
        // pane has no room for both.
        control_band(palette)
            .flex_wrap()
            .children(steps)
            .child(Self::web_address(
                &pane_id,
                field,
                Some(page.clone()),
                palette,
                cx,
            ))
            .children(match badge {
                Badge::Nothing => None,
                Badge::YourTurn => {
                    let owner = pane_id.clone();
                    let page = page.clone();
                    Some(
                        pressable(
                            super::cards::button(
                                super::ui::id("web-hand-back", &pane_id),
                                super::cards::Role::Secondary,
                                "Hand back to the agent",
                                palette,
                            ),
                            true,
                            cx,
                            move |this, cx| {
                                page.control().hand_back();
                                this.web_state(&owner, cx);
                            },
                        )
                        .into_any_element(),
                    )
                }
                Badge::AgentDriving(words) => Some(agent_driving(words, palette)),
            })
            .into_any_element()
    }

    /// The page's `<select>` list, drawn with the app's popup menu at the element's rectangle.
    fn web_option_menu(
        &self,
        pane_id: &str,
        surface: Option<&gpui::Entity<crate::web_surface::WebSurface>>,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let surface = surface?;
        let (option_menu, highlighted, scroll) = {
            let read = surface.read(cx);
            let (option_menu, highlighted, scroll) = read.option_menu()?;
            (option_menu.clone(), highlighted, scroll)
        };
        let menu_id = option_menu.id;
        let rows = option_menu
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let key = format!("web-option-{pane_id}-{index}");
                if item.group_label {
                    return super::menus::heading(palette, &item.label).into_any_element();
                }
                let mut row = if item.enabled {
                    super::menus::choice(palette, &key, item.label.clone(), item.selected)
                } else {
                    super::menus::row_frame(palette, &key, (menu::ROW_HEIGHT, item.selected, false))
                        .child(super::menus::label_cell(item.label.clone().into()))
                        .child(super::menus::check_slot(palette, item.selected))
                };
                if item.group_child {
                    row = row.pl(px(space::X18));
                }
                if !item.enabled {
                    return row.into_any_element();
                }
                if highlighted == Some(index) {
                    row = row.bg(rgb(palette.hover));
                }
                let surface = surface.clone();
                let row = row.on_mouse_move(cx.listener(move |_, _, _, cx| {
                    if surface.read(cx).highlighted() != Some(index) {
                        surface.update(cx, |surface, _| surface.set_highlighted(index));
                        cx.notify();
                    }
                }));
                let owner = pane_id.to_owned();
                super::menus::on_pick(row, cx, move |this, cx| {
                    this.choose_web_option(&owner, menu_id, index, cx);
                })
            })
            .collect();
        let rect = option_menu.rect;
        let anchor = div()
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.width as f32))
            .h(px(rect.height as f32))
            .child(super::menus::popup_list(
                palette,
                Anchor::TopLeft,
                (0.0, rect.height as f32 + popup_fit::GAP),
                rows,
                &scroll,
                cx,
            ));
        Some(anchor.into_any_element())
    }

    /// The well of the address line. A press in it is the person's use of the pane.
    fn web_address(
        pane_id: &str,
        field: Option<gpui::Entity<crate::composer_field::ComposerField>>,
        page: Option<std::sync::Arc<crate::web_page::WebPage>>,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let owner = pane_id.to_owned();
        let escape_owner = pane_id.to_owned();
        let escape_field = field.clone();
        let escape_page = page;
        row()
            .id(super::ui::id("web-address", pane_id))
            .debug_selector(|| "web-address".to_owned())
            .flex_1()
            .min_w(px(desktop::WEB_ADDRESS_MINIMUM_WIDTH))
            .h(px(layout::SEARCH_FIELD_HEIGHT))
            .text_size(px(type_scale::BODY))
            .bg(rgb(palette.face))
            .rounded(px(radius::COMPACT))
            .px(px(space::X8))
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.platform
                    && let Some(field) = &escape_field
                {
                    let url = escape_page
                        .as_ref()
                        .map(|page| {
                            let url = page.state().url;
                            page.revert_address(&url);
                            url
                        })
                        .unwrap_or_else(|| this.panes.of(&escape_owner).web.shown.clone());
                    field.update(cx, |field, cx| field.replace(&url, cx));
                    this.panes.of(&escape_owner).web.shown = url;
                    cx.stop_propagation();
                }
            }))
            // One listener, not a note beside `own_press`: of two on one element the later runs
            // first, and its stop would end the press before the other heard it.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.note_web(&owner, PersonInput::Address) {
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            // One line, cut at the field's edge: an address that wrapped was drawn in pieces.
            .child(grow().overflow_hidden().whitespace_nowrap().children(field))
    }
}

impl Workbench {
    /// The web place when the workspace has no web pane: the one thing to do there.
    pub(super) fn web_empty(
        &mut self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> AnyElement {
        if let Some(notice) = self.web_refusal(Some(self.machines.in_view()), palette) {
            return super::ui::pane_card_shell(palette)
                .child(notice)
                .into_any_element();
        }
        let enabled = self.state.connection == soyeht_client::Connection::Connected
            && self
                .state
                .selected_workspace_id()
                .is_some_and(|ws| !self.state.web_open_pending(&ws));
        super::ui::pane_card_shell(palette)
            .child(
                page_to_open(
                    ("Open a page to begin", "Your own login stays in this pane."),
                    (super::ui::id("open-web", "place"), "Open a web pane"),
                    enabled,
                    palette,
                    cx,
                    Workbench::open_web,
                )
                .debug_selector(|| "web-empty-open".to_owned()),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        composer_field::{ComposerField, new_field},
        theme::Palette,
        workbench::{Workbench, machines::testing, noted},
    };
    use gpui::{
        Context, Entity, IntoElement, Modifiers, ParentElement, Styled, TestAppContext,
        VisualTestContext, div,
    };
    use soyeht_client::{Event, web_host::PersonInput};

    /// The address well alone, with a field in it: a whole web pane needs a system web view.
    struct AddressLine {
        workbench: Entity<Workbench>,
        field: Entity<ComposerField>,
        palette: &'static Palette,
    }

    impl gpui::Render for AddressLine {
        fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (field, palette) = (self.field.clone(), self.palette);
            let line = self.workbench.update(cx, |_, cx| {
                Workbench::web_address("t", Some(field), None, palette, cx)
            });
            div().flex().w_full().child(line)
        }
    }

    /// The address well of `workbench` in a window of its own, drawn once, and its field.
    fn address_line(
        cx: &mut TestAppContext,
        workbench: Entity<Workbench>,
    ) -> (Entity<ComposerField>, &mut VisualTestContext) {
        let palette = crate::theme::ThemeName::NeoMilk.palette();
        let field = cx.update(|cx| new_field(palette, cx));
        let (_, window) = cx.add_window_view(|_, _| AddressLine {
            workbench,
            field: field.clone(),
            palette,
        });
        window.run_until_parked();
        (field, window)
    }

    #[gpui::test]
    fn a_press_on_the_address_is_the_persons_use_of_the_pane(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        let (_, window) = address_line(cx, workbench);
        let line = window.debug_bounds("web-address").unwrap();
        noted::take();
        window.simulate_click(line.center(), Modifiers::default());
        assert_eq!(noted::take(), [("t".to_owned(), PersonInput::Address)]);
    }

    #[gpui::test]
    fn a_web_pane_of_another_machine_says_it_cannot_be_shown_here(cx: &mut TestAppContext) {
        for remote in [true, false] {
            let workbench = testing::window(cx, remote);
            workbench.update(cx, |this, cx| {
                testing::tell(this, vec![Event::Connected(testing::snapshot("web"))], cx);
            });
            assert_eq!(testing::draws(cx, &workbench, "web-pane-refusal"), remote);
        }
    }

    #[gpui::test]
    fn escape_in_the_web_address_puts_the_pages_address_back(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, _| {
            this.panes.of("t").web.shown = "https://example.com/".into();
        });
        let (field, window) = address_line(cx, workbench);
        field.update(window, |field, cx| field.replace("https://half-typed", cx));
        window.update(|window, cx| {
            window.focus(&gpui::Focusable::focus_handle(&field, cx), cx);
        });
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        let text = cx.read(|cx| field.read(cx).draft().text().to_owned());
        assert_eq!(text, "https://example.com/");
    }

    #[gpui::test]
    fn address_field_focus_is_queried_directly_without_needing_a_paint(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        let (field, window) = address_line(cx, workbench.clone());
        window.update(|window, cx| {
            let handle = gpui::Focusable::focus_handle(&field, cx);
            window.focus(&handle, cx);
        });
        let focused = workbench.update(window, |_, cx| Workbench::field_is_focused(&field, cx));
        assert!(focused);
        window.update(|window, _| {
            window.blur();
        });
        let focused = workbench.update(window, |_, cx| Workbench::field_is_focused(&field, cx));
        assert!(!focused);
    }

    #[gpui::test]
    fn empty_web_place_refuses_remote_machine_and_missing_webview(cx: &mut TestAppContext) {
        for (remote, refusal) in [(true, true), (false, false)] {
            let workbench = testing::window(cx, remote);
            workbench.update(cx, |this, cx| {
                let connected = Event::Connected(testing::snapshot("agent"));
                testing::tell(this, vec![connected], cx);
                this.select_destination(crate::destination::Destination::Web, cx);
            });
            assert_eq!(testing::draws(cx, &workbench, "web-pane-refusal"), refusal);
            assert!(!testing::draws(cx, &workbench, "web-empty-open"));
        }
    }

    #[test]
    fn blank_and_crashed_pages_do_not_show_the_web_surface() {
        let loaded = soyeht_webview::PageState {
            url: "https://example.com/".into(),
            loading: false,
            ..soyeht_webview::PageState::default()
        };
        assert!(super::shows_surface(&loaded, false));
        assert!(!super::shows_surface(&loaded, true));
        assert!(super::can_reload(&loaded));
        for blank_url in ["", "about:blank"] {
            let idle = soyeht_webview::PageState {
                url: blank_url.into(),
                loading: false,
                ..soyeht_webview::PageState::default()
            };
            let loading = soyeht_webview::PageState {
                loading: true,
                ..idle.clone()
            };
            assert!(!super::shows_surface(&idle, false), "{blank_url}");
            assert!(super::shows_surface(&loading, false), "{blank_url}");
            assert!(!super::can_reload(&idle), "{blank_url}");
        }
    }
}
