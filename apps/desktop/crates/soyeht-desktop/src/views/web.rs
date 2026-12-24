//! A web pane's body: the controls over the page (back, forward, reload and the address) and the
//! page itself, which the system's web view draws (ADR 0110).

use super::{
    prelude::*,
    ui::{control_band, icon_button, pressable},
};
use crate::{
    composer_field::{ComposerEvent, new_field},
    theme::{Palette, desktop, layout, radius, space, type_scale},
    web_surface::new_surface,
};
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

impl Workbench {
    pub(super) fn web_body(
        &mut self,
        pane_id: &str,
        colors: &'static Palette,
        context: &mut Context<Self>,
    ) -> AnyElement {
        let (palette, cx) = (colors, context);
        // Another machine's web pane is drawn by the app there, never by a page of this computer.
        let machine = self.state.pane(pane_id).map(|_| self.machines.in_view());
        if let Some(words) = machines::web_pane_refusal(machine) {
            return div()
                .flex_1()
                .flex()
                .debug_selector(|| "web-pane-refusal".to_owned())
                .child(super::pane::notice_body(palette, words))
                .into_any_element();
        }
        let Some(registry) = self.web.clone() else {
            return super::pane::notice_body(palette, &super::ui::not_available("Web panes"));
        };
        if let Some(error) = registry.unavailable() {
            return super::pane::notice_body(palette, &unavailable_message(&error));
        }
        let Some(page) = registry.get(pane_id) else {
            return super::pane::notice_body(palette, "Opening the page\u{2026}");
        };
        let pane_id = pane_id.to_owned();
        self.web_shown.insert(pane_id.clone());
        let state = page.state();
        let (surface, field) = self.web_widgets(&pane_id, &page, palette, cx);
        let badge = self
            .state
            .web_badge(&pane_id, page.control().person_has_control(), &state.url);
        let band = Self::web_controls(&pane_id, &page, &state, badge, field, palette, cx);
        // What an agent asks about the signed-in session of this site waits above the page.
        let question = self
            .state
            .web_permission(&pane_id)
            .cloned()
            .map(|request| super::permission::card(&pane_id, &request, palette, cx));
        // A page with nothing to show is not drawn: the web view's blank sheet is white, and the
        // pane says what to do instead, in the palette.
        let blank = (state.url.is_empty() || state.url == "about:blank") && !state.loading;
        column()
            .flex_1()
            .min_h_0()
            .child(band)
            .children(question)
            .child(if blank {
                blank_page(palette)
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .children(surface)
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl Workbench {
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
            self.panes.of(&pane_id).web.surface = Some(surface);
        }
        if self.panes.of(&pane_id).web.address.is_none() {
            let field = new_field(palette, cx);
            let owner = pane_id.clone();
            cx.subscribe(&field, move |this, field, event: &ComposerEvent, cx| {
                if *event == ComposerEvent::Submit {
                    let typed = field.read(cx).draft().text().replace(['\n', '\r'], "");
                    // What the person typed is theirs no more once it is sent: the page's own
                    // address replaces it when the page has moved.
                    this.panes.of(&owner).web.shown.clone_from(&typed);
                    this.web_go(&owner, &typed, cx);
                    this.focus_request = Some(owner.clone());
                }
            })
            .detach();
            self.panes.of(&pane_id).web.address = Some(field);
        }
        let ui = self.panes.of(&pane_id);
        let (surface, field) = (ui.web.surface.clone(), ui.web.address.clone());
        let covered = self.web_covered();
        if let Some(surface) = &surface {
            surface.update(cx, |surface, _| {
                surface.style(palette);
                surface.cover(covered);
            });
        }
        if let Some(field) = &field {
            field.update(cx, |field, _| field.style(palette, "Enter an address"));
        }
        (surface, field)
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
                !state.url.is_empty(),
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
            .child(Self::web_address(&pane_id, field, palette, cx))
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

    /// The well of the address line. A press in it is the person's use of the pane.
    fn web_address(
        pane_id: &str,
        field: Option<gpui::Entity<crate::composer_field::ComposerField>>,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let owner = pane_id.to_owned();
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
            // One listener, not a note beside `own_press`: of two on one element the later runs
            // first, and its stop would end the press before the other heard it.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.note_web(&owner, PersonInput::Address);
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
        super::ui::pane_card_shell(palette)
            .child(
                super::ui::empty_state(
                    palette,
                    Some(Icon::Globe),
                    "Open a page to begin",
                    Some("Your own login stays in this pane.".into()),
                )
                .child(pressable(
                    super::cards::button(
                        super::ui::id("open-web", "place"),
                        super::cards::Role::Primary,
                        "Open a web pane",
                        palette,
                    ),
                    true,
                    cx,
                    Workbench::open_web,
                )),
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
        Context, Entity, IntoElement, Modifiers, ParentElement, Styled, TestAppContext, div,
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
                Workbench::web_address("t", Some(field), palette, cx)
            });
            div().flex().w_full().child(line)
        }
    }

    #[gpui::test]
    fn a_press_on_the_address_is_the_persons_use_of_the_pane(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        let palette = crate::theme::ThemeName::NeoMilk.palette();
        let field = cx.update(|cx| new_field(palette, cx));
        let (_, window) = cx.add_window_view(|_, _| AddressLine {
            workbench,
            field,
            palette,
        });
        window.run_until_parked();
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
}
