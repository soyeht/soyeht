//! The top bar of the Mac window: the rail toggle, the workspace tabs as rounded pills with a
//! close mark, a "+N" pill for the tabs that do not fit, the "+" that opens a pane, and on
//! Linux and Windows the window controls.

use super::{
    harness_menu::{Pick, Picker},
    inbox_popover::inbox_popover,
    menus,
    ui::{
        ChromeBold, HoverFill, OwnPress, Typeface, edge_fades, hidden_ends, hint, icon, id, row,
        spacer, text_width, top_bar_button, waiting_badge, working_dot,
    },
    window_controls,
};
use crate::{
    assets::Icon,
    open_menu::Menu,
    rename::RenameTarget,
    shortcuts,
    theme::{Palette, desktop, glyph, layout, pane_interior, radius, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    Anchor, AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, point, prelude::FluentBuilder, px, rgb,
};
use soyeht_client::{Connection, avatar_settings::initial};
use soyeht_protocol::client_policy::PaneShortcut;
use std::rc::Rc;

/// Room kept for dragging the window by the bar.
const MINIMUM_DRAG: f32 = desktop::MINIMUM_DRAG_WIDTH;

impl Workbench {
    pub(super) fn top_bar(
        &mut self,
        palette: &'static Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gap = space::X10;
        let on_mac = shortcuts::ON_MAC;
        let leading = if on_mac {
            layout::TOP_BAR_LEADING_INSET
        } else {
            space::X12
        };
        let shown = if on_mac {
            Vec::new()
        } else {
            window_controls::visible(window)
        };
        let strip = self.tab_strip(palette, window, cx);
        let hidden = strip.hidden;
        let connected = self.state.connection == Connection::Connected;
        let reconnecting = !connected && !matches!(self.state.connection, Connection::Connecting);

        row()
            .w_full()
            .h(px(layout::TOP_BAR_HEIGHT))
            .flex_none()
            .gap(px(gap))
            .pl(px(leading))
            .pr(px(space::X12))
            .child(self.rail_toggle(palette, cx))
            .child(strip.element)
            .child(window_controls::drag_area(
                spacer().min_w(px(MINIMUM_DRAG)),
                cx,
            ))
            .children((!hidden.is_empty()).then(|| self.overflow(&hidden, palette, cx)))
            .children(
                self.state
                    .trust_marker()
                    .map(|note| self.trust_shield(note, palette, cx)),
            )
            .child(self.inbox_button(palette, cx))
            .child(self.new_pane_button(connected, palette, cx))
            .children(reconnecting.then(|| reconnecting_note(palette)))
            .children((!shown.is_empty()).then(|| window_controls::controls(&shown, palette, cx)))
    }

    /// The workspace tabs in a strip that scrolls sideways, as the Mac's does: a fade over each end
    /// that hides tabs, with a chevron on it that moves the strip to the next hidden tab, and the
    /// active tab scrolled into view when it changes. The tabs that are not wholly in view, as
    /// the last frame laid them out, are the ones the "+N" button lists.
    fn tab_strip(
        &mut self,
        palette: &'static Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> TabStrip {
        let workspaces = self.state.workspaces();
        let ids: Vec<(String, String)> = workspaces
            .iter()
            .map(|w| (w.workspace_id.clone(), w.name.clone()))
            .collect();
        let folders: Vec<String> = workspaces
            .iter()
            .map(|w| folder_name(&w.path).to_owned())
            .collect();
        let selected = self
            .state
            .selected_workspace()
            .map(|w| w.workspace_id.clone());
        if ids.is_empty() {
            // With no tab the strip shrinks to nothing while its padding stays, which reads as
            // content hidden past the right end and drew a stray chevron on the empty state.
            self.stage.hidden_tabs = 0;
            return TabStrip {
                element: div().into_any_element(),
                hidden: Vec::new(),
            };
        }
        let active = ids.iter().position(|(id, _)| Some(id) == selected.as_ref());
        let viewport = self.stage.tab_scroll.bounds();
        self.reveal_active_tab(selected, active);
        let hidden: Vec<usize> = (0..ids.len())
            .filter(|&index| {
                self.stage
                    .tab_scroll
                    .bounds_for_item(index)
                    .is_some_and(|tab| {
                        viewport.size.width > px(0.0)
                            && (tab.left() < viewport.left() || tab.right() > viewport.right())
                    })
            })
            .collect();
        if hidden.len() != self.stage.hidden_tabs {
            // The "+N" button changes the strip's room: lay it out again with the new count.
            self.stage.hidden_tabs = hidden.len();
            notify_after_draw(cx);
        }
        let (left, right) = hidden_ends(&self.stage.tab_scroll);
        let first_hidden = hidden.first().copied();
        let last_hidden = hidden.last().copied();
        let tabs: Vec<AnyElement> = ids
            .iter()
            .enumerate()
            .map(|(index, (id, name))| {
                let folder = folders.get(index).map_or("", String::as_str);
                self.tab(
                    id,
                    (name, folder),
                    Some(index) == active,
                    palette,
                    window,
                    cx,
                )
            })
            .collect();
        let clearance = TAB_CLEARANCE;
        let chevron = |key: &'static str, glyph: Icon, target: Option<usize>| {
            row()
                .id(key)
                .absolute()
                .top_0()
                .bottom_0()
                .when(key == "tabs-scroll-left", |end| end.left(px(space::X2)))
                .when(key == "tabs-scroll-right", |end| end.right(px(space::X2)))
                .cursor_pointer()
                .own_press()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(index) = target {
                        this.stage.tab_scroll.scroll_to_item(index);
                        cx.notify();
                    }
                }))
                .child(icon(glyph, glyph::CHEVRON, palette.ink))
                .into_any_element()
        };
        let mut strip = div()
            .id("workspace-tabs")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::X10))
            .p(px(clearance))
            .overflow_x_scroll()
            .track_scroll(&self.stage.tab_scroll)
            .children(tabs);
        strip.style().flex_shrink = Some(1.0);
        let element = div()
            .relative()
            .flex()
            .flex_shrink(1.0)
            .min_w_0()
            .h(px(layout::WORKSPACE_TAB_HEIGHT + 2.0 * clearance))
            .child(strip)
            .children(edge_fades(&self.stage.tab_scroll, palette.window))
            .children(left.then(|| chevron("tabs-scroll-left", Icon::ChevronLeft, first_hidden)))
            .children(right.then(|| chevron("tabs-scroll-right", Icon::ChevronRight, last_hidden)))
            .into_any_element();
        TabStrip {
            element,
            hidden: hidden.into_iter().map(|index| ids[index].clone()).collect(),
        }
    }

    /// The active tab is brought into view by the smallest move that shows all of it, once the
    /// strip has been laid out and its tab has a place.
    fn reveal_active_tab(&mut self, selected: Option<String>, active: Option<usize>) {
        let viewport = self.stage.tab_scroll.bounds();
        let tab = active.and_then(|index| self.stage.tab_scroll.bounds_for_item(index));
        let (true, Some(tab)) = (
            self.stage.revealed_tab != selected && viewport.size.width > px(0.0),
            tab,
        ) else {
            return;
        };
        let clearance = px(TAB_CLEARANCE);
        let shift = if tab.left() < viewport.left() + clearance {
            viewport.left() + clearance - tab.left()
        } else if tab.right() > viewport.right() - clearance {
            viewport.right() - clearance - tab.right()
        } else {
            px(0.0)
        };
        let offset = self.stage.tab_scroll.offset();
        self.stage
            .tab_scroll
            .set_offset(point(offset.x + shift, offset.y));
        self.stage.revealed_tab = selected;
    }

    /// While the selected workspace's folder is restricted or undecided: a shield that says what
    /// that means and asks the question again. The rule is the client state's (`trust_marker`).
    fn trust_shield(
        &self,
        note: &'static str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
            .id("trust-marker")
            .cursor_pointer()
            .hover_fill(palette)
            .tooltip(hint(note, palette))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reopen_trust_prompt(cx)))
            .child(icon(Icon::Shield, glyph::TOP_BAR_NEW_PANE, palette.ink))
            .into_any_element()
    }

    fn rail_toggle(&self, palette: &'static Palette, cx: &mut Context<Self>) -> AnyElement {
        top_bar_button(radius::CONTROL, layout::TOP_BAR_CONTROL_HEIGHT)
            .id("toggle-rail")
            .bg(rgb(palette.face))
            .cursor_pointer()
            .tooltip(hint("Toggle app bar", palette))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_rail(cx)))
            .child(icon(Icon::Grid, glyph::TOP_BAR_TOGGLE, palette.ink))
            .into_any_element()
    }

    /// A workspace's tab, flat: the selected one on the pane's own `face`, the others on the
    /// window. A workspace with an avatar shows the avatar's face and name with the folder's name
    /// under it, in ink; one without shows its own name.
    fn tab(
        &self,
        workspace_id: &str,
        (name, folder): (&str, &str),
        selected: bool,
        palette: &'static Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Beside the name: how many requests wait in the workspace, else a dot while an agent
        // of it works.
        let waiting = self.state.waiting_requests(Some(workspace_id));
        let working = self.state.has_working_agent(Some(workspace_id));
        let select_id = workspace_id.to_owned();
        let close_id = workspace_id.to_owned();
        let current_name = name.to_owned();
        let target = RenameTarget::Workspace(workspace_id.to_owned());
        let editing = self.rename_field(&target);
        let avatar = self.state.workspace_avatar(workspace_id);
        let shown = avatar.map_or(name, |(_, avatar_name)| avatar_name);
        let beside = if waiting > 0 {
            Beside::Waiting(waiting)
        } else if working {
            Beside::Working
        } else {
            Beside::Nothing
        };
        let text = tab_text((shown, folder), beside, avatar.is_some(), window);
        let label = div()
            .chrome()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(type_scale::CAPTION));
        let label = match editing {
            Some(field) => {
                field.update(cx, |field, _| field.style(palette, "Name"));
                label
                    .min_w(px(desktop::RENAME_FIELD_MIN_WIDTH))
                    .child(field)
            }
            None => name_label(label, shown, text.name_width, palette),
        };
        let titles = tab_titles(
            label,
            (waiting, waiting == 0 && working),
            avatar
                .filter(|_| !folder.is_empty())
                .map(|_| (folder, text.folder_width)),
            palette,
        );
        let face =
            avatar.map(|(avatar_id, avatar_name)| self.tab_face(avatar_id, avatar_name, palette));
        row()
            .id(id("workspace-tab", workspace_id))
            .rounded(px(radius::PILL))
            .h(px(layout::WORKSPACE_TAB_HEIGHT))
            .max_w(px(layout::WORKSPACE_TAB_MAXIMUM_WIDTH))
            .flex_none()
            .gap(px(space::X8))
            .pl(px(if face.is_some() {
                space::X4
            } else {
                space::X12
            }))
            .pr(px(space::X12))
            .cursor_pointer()
            .when(selected, |tab| tab.bg(rgb(palette.face)))
            .when(!selected, |tab| tab.hover_fill(palette))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // The name is a field while it is edited: a click in it is the caret's.
                if this.rename_field(&target).is_some() {
                    return;
                }
                if event.click_count() >= 2 {
                    this.begin_rename(target.clone(), &current_name, window, cx);
                    return;
                }
                this.select_workspace(&select_id, cx);
                if let Some(pane_id) = this.state.focused_pane().map(|p| p.pane_id.clone()) {
                    this.focus_input(&pane_id, window, cx);
                }
            }))
            // The name is in the tooltip only when the tab cuts it short, as the Mac's `.help(name)`
            // is of use only then: a name that is all in view needs no second reading.
            .when(text.name_cut || text.folder_cut, |tab| {
                let tip = if text.folder_cut {
                    format!("{shown}\n{folder}")
                } else {
                    shown.to_owned()
                };
                tab.tooltip(hint(tip, palette))
            })
            .children(face)
            .child(titles)
            .child(
                div()
                    .id(id("workspace-close", workspace_id))
                    .flex_none()
                    .p(px(space::X2))
                    .cursor_pointer()
                    .own_press()
                    .tooltip(hint(format!("Close {name}"), palette))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.request_close_workspace(&close_id, cx);
                        cx.stop_propagation();
                    }))
                    .child(icon(Icon::Close, glyph::TAB_CLOSE, palette.muted)),
            )
            .into_any_element()
    }

    /// The avatar's face in a round frame: its picture when this device keeps one, else its
    /// initial on the well.
    fn tab_face(&self, avatar_id: &str, name: &str, palette: &Palette) -> AnyElement {
        let side = layout::WORKSPACE_TAB_FACE;
        match self.stage.face_of(avatar_id) {
            Some(file) => img(file)
                .size(px(side))
                .flex_none()
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => row()
                .size(px(side))
                .flex_none()
                .justify_center()
                .bg(rgb(palette.canvas))
                .rounded_full()
                .chrome()
                .font_weight(FontWeight::BOLD)
                .text_size(px(type_scale::CONTROL))
                .text_color(rgb(palette.secondary))
                .child(initial(name))
                .into_any_element(),
        }
    }

    fn overflow(
        &mut self,
        hidden: &[(String, String)],
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.menus.is_open(&Menu::Overflow);
        let rows: Vec<AnyElement> = hidden
            .iter()
            .map(|(workspace_id, name)| {
                let picked = workspace_id.clone();
                menus::on_pick(
                    menus::item(palette, workspace_id, name.clone(), false),
                    cx,
                    move |this, cx| {
                        this.select_workspace(&picked, cx);
                        this.close_menu(cx);
                    },
                )
            })
            .collect();
        with_list(
            palette,
            open,
            (
                layout::WORKSPACE_OVERFLOW_BUTTON_WIDTH,
                layout::WORKSPACE_OVERFLOW_POPOVER_MAXIMUM_HEIGHT,
            ),
            rows,
            cx,
            top_bar_button(radius::PILL, layout::WORKSPACE_OVERFLOW_BUTTON_WIDTH)
                .id("workspace-tabs-overflow")
                .bg(rgb(palette.face))
                .cursor_pointer()
                .chrome_bold(type_scale::CAPTION)
                .text_color(rgb(palette.accent))
                .tooltip(hint(
                    format!("Show {} more workspaces", hidden.len()),
                    palette,
                ))
                .on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_menu(Menu::Overflow, cx)),
                )
                .child(format!("+{}", hidden.len())),
        )
    }

    /// The tray that opens the needs-you picker, with the count of the agents that wait for the
    /// person on it (contract 24).
    fn inbox_button(&mut self, palette: &'static Palette, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.state.connection == Connection::Connected;
        let open = self.menus.is_open(&Menu::Inbox);
        let waiting = self.state.needs_you_count();
        let popover = open.then(|| inbox_popover(palette, self, cx));
        let button = popup_button(
            palette,
            ("needs-you", Menu::Inbox, Icon::Inbox),
            (
                connected,
                format!("Needs you ({})", shortcuts::NEEDS_YOU.label()),
            ),
            cx,
        )
        .relative()
        .children((waiting > 0).then(|| {
            div()
                .absolute()
                .top_0()
                .right_0()
                .child(waiting_badge(waiting, palette))
        }));
        with_body(
            palette,
            popover,
            (
                layout::TOP_BAR_CONTROL_HEIGHT,
                desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
            ),
            cx,
            button,
        )
    }

    fn new_pane_button(
        &mut self,
        connected: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.menus.is_open(&Menu::NewPane);
        let rows = self.new_pane_rows(open, palette, cx);
        let new_pane_tip = shortcuts::with_key(
            "Open a terminal, editor or agent pane",
            PaneShortcut::NewPane,
        );
        let button = popup_button(
            palette,
            ("new-pane", Menu::NewPane, Icon::Plus),
            (connected, new_pane_tip),
            cx,
        );
        // The agents are in this menu: it grows to what the window has room for.
        with_list(
            palette,
            open,
            (
                layout::TOP_BAR_CONTROL_HEIGHT,
                desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT,
            ),
            rows,
            cx,
            button,
        )
    }
}

type PaneOpener = fn(&mut Workbench, &mut Context<Workbench>);

/// The kinds the "+" button opens besides an agent, each with the row's id, its words and what
/// opens it. A kind the desktop client cannot draw has no row: its place says so instead
/// (`views::ui::not_available`), so the menu never leads to a pane that is only a notice. A web
/// pane is drawn where the system has a web view (`soyeht_webview::supported`), and diff has no
/// pane at all.
fn open_pane_entries() -> Vec<(&'static str, &'static str, PaneOpener)> {
    let mut entries: Vec<(&'static str, &'static str, PaneOpener)> = vec![
        ("terminal", "Terminal", |this, cx| this.open_pane(None, cx)),
        ("editor", "Editor", Workbench::open_editor_place),
        ("text", "Text", Workbench::open_new_text),
        (
            "presentation",
            "Presentation",
            Workbench::open_new_presentation,
        ),
        ("screenplay", "Screenplay", Workbench::open_new_screenplay),
    ];
    if soyeht_webview::supported() {
        entries.insert(2, ("web", "Web", Workbench::open_web));
    }
    entries
}

impl Workbench {
    /// The list of the "+" button while it is `open`: a folder to open as a workspace and, once there is a workspace,
    /// the panes it can open.
    fn new_pane_rows(
        &mut self,
        open: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !open {
            return Vec::new();
        }
        let folder = menus::on_pick(
            menus::item(palette, "folder", "Folder\u{2026}", false),
            cx,
            Workbench::choose_folder,
        );
        let start = menus::on_pick(
            menus::item(palette, "start-agent", "Start with an agent\u{2026}", false),
            cx,
            Workbench::open_start,
        );
        let mut rows = vec![
            menus::heading(palette, "Start").into_any_element(),
            start,
            menus::heading(palette, "Open a workspace").into_any_element(),
            folder,
        ];
        let recent = menus::folder_rows(
            ("recent-folder", ""),
            palette,
            self.state.recent_folders(),
            cx,
            |this, path, cx| this.open_folder_path(std::path::Path::new(path), cx),
        );
        if self.state.selected_workspace().is_none() {
            rows.extend(recent);
            return rows;
        }
        let pick: Pick = Rc::new(|this, harness, cx| this.open_pane(Some(harness.to_owned()), cx));
        rows.push(menus::heading(palette, "Open a pane").into_any_element());
        for (id, label, open) in open_pane_entries() {
            rows.push(menus::on_pick(
                menus::item(palette, id, label, false),
                cx,
                open,
            ));
        }
        rows.extend(self.harness_rows(Picker::default(), palette, &pick, cx));
        // The avatar of the workspace, from an engine that has avatars: a workspace with none has no
        // avatar pane to open its screen from.
        if self.state.avatars_offered() {
            rows.push(menus::heading(palette, "Avatar").into_any_element());
            rows.push(menus::on_pick(
                menus::item(
                    palette,
                    "avatar-settings",
                    "Avatar of This Workspace\u{2026}",
                    false,
                ),
                cx,
                |this, cx| {
                    if let Some(workspace_id) = this.state.selected_workspace_id() {
                        crate::avatar_settings_ui::open(this, &workspace_id, cx);
                    }
                },
            ));
        }
        // The folders come last: when the window cannot hold the whole list, what is cut is
        // what is opened least, and the agents stay in view.
        rows.extend(recent);
        rows
    }
}

/// A button of the top bar and, while `open`, the list of `rows` under its right edge, as tall as
/// `max_height` at most. `width` is the button's width, which puts the list's corner under it.
fn with_list(
    palette: &'static Palette,
    open: bool,
    size: (f32, f32),
    rows: Vec<AnyElement>,
    cx: &mut Context<Workbench>,
    button: impl IntoElement,
) -> AnyElement {
    with_body(palette, open.then(|| menus::list(rows)), size, cx, button)
}

/// `button` with the popup of `body` beside it while there is one.
fn with_body(
    palette: &'static Palette,
    body: Option<Div>,
    (width, max_height): (f32, f32),
    cx: &mut Context<Workbench>,
    button: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .child(button)
        .children(body.map(|body| {
            menus::popup_up_to(
                palette,
                Anchor::TopRight,
                (width, layout::TOP_BAR_CONTROL_HEIGHT + space::X6),
                max_height,
                body,
                cx,
            )
        }))
        .into_any_element()
}

/// The round button of the top bar that opens `menu`: dimmed and without a pointer while the
/// engine is out of reach.
fn popup_button(
    palette: &'static Palette,
    (key, menu, symbol): (&'static str, Menu, Icon),
    (connected, note): (bool, impl Into<SharedString>),
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    top_bar_button(radius::PILL, layout::TOP_BAR_CONTROL_HEIGHT)
        .id(key)
        .hover_fill(palette)
        .when(!connected, |button| {
            button.opacity(pane_interior::DISABLED_OPACITY)
        })
        .when(connected, |button| button.cursor_pointer())
        .tooltip(hint(note, palette))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if connected {
                this.toggle_menu(menu.clone(), cx);
            }
        }))
        .child(icon(symbol, glyph::TOP_BAR_NEW_PANE, palette.ink))
}

/// The strip of tabs and the workspaces whose tabs are not wholly in view.
struct TabStrip {
    element: AnyElement,
    hidden: Vec<(String, String)>,
}

/// The name of a tab: as wide as its text (`TabText::name_width`), whatever the columns around it
/// are sized by, and cut with an ellipsis only where the text is wider than the room.
pub(super) fn name_label(label: Div, name: &str, width: f32, palette: &Palette) -> Div {
    label
        .w(px(width))
        .min_w_0()
        .truncate()
        .text_color(rgb(palette.ink))
        .child(SharedString::from(name.to_owned()))
}

/// The two lines of a tab: the name with the badge of what waits or the dot of what works beside
/// it, and under it the folder when there is one to show.
pub(super) fn tab_titles(
    label: Div,
    (waiting, working): (usize, bool),
    folder: Option<(&str, f32)>,
    palette: &Palette,
) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            row()
                .min_w_0()
                .gap(px(space::X8))
                .child(label)
                .children((waiting > 0).then(|| waiting_badge(waiting, palette)))
                .children(working.then(|| working_dot(palette))),
        )
        .children(folder.map(|(folder, width)| {
            div()
                .w(px(width))
                .min_w_0()
                .text_size(px(type_scale::SMALL))
                .chrome()
                .truncate()
                .text_color(rgb(palette.secondary))
                .child(SharedString::from(folder.to_owned()))
        }))
}

/// What a tab's text takes: the width of the name and of the folder line, as wide as the text but
/// no wider than the room the tab leaves it, and whether either is cut short. The widths are given
/// to the lines, so that a line is as wide as its text however the columns around it are sized.
struct TabText {
    name_width: f32,
    folder_width: f32,
    name_cut: bool,
    folder_cut: bool,
}

/// The tab is as wide as `WORKSPACE_TAB_MAXIMUM_WIDTH` at most; what is left for text is that less
/// its padding, the avatar's face and the gaps beside it, the close button and, for the name only,
/// the badge or the dot beside it.
fn tab_text((name, folder): (&str, &str), beside: Beside, face: bool, window: &Window) -> TabText {
    let beside_name = match beside {
        Beside::Waiting(count) => {
            space::X8
                + 2.0 * space::X6
                + text_width(
                    window,
                    &count.to_string(),
                    type_scale::MICRO,
                    FontWeight::BOLD,
                )
        }
        Beside::Working => space::X8 + space::X7,
        Beside::Nothing => 0.0,
    };
    let close = 2.0 * space::X2 + glyph::TAB_CLOSE;
    let face_room = if face {
        layout::WORKSPACE_TAB_FACE + space::X8
    } else {
        0.0
    };
    let left = if face { space::X4 } else { space::X12 };
    let room =
        layout::WORKSPACE_TAB_MAXIMUM_WIDTH - left - space::X12 - face_room - space::X8 - close;
    let name_text = text_width(window, name, type_scale::CAPTION, FontWeight::SEMIBOLD);
    let folder_text = if face && !folder.is_empty() {
        text_width(window, folder, type_scale::SMALL, FontWeight::NORMAL)
    } else {
        0.0
    };
    TabText {
        name_width: name_text.min(room - beside_name).ceil(),
        folder_width: folder_text.min(room).ceil(),
        name_cut: name_text > room - beside_name,
        folder_cut: folder_text > room,
    }
}

/// What stands beside a tab's name.
#[derive(Clone, Copy)]
enum Beside {
    Waiting(usize),
    Working,
    Nothing,
}

/// The room a strip that clips its tabs leaves around them.
const TAB_CLEARANCE: f32 = space::X2;

/// The last folder of a workspace's path.
fn folder_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

fn reconnecting_note(palette: &Palette) -> AnyElement {
    row()
        .flex_none()
        .gap(px(space::X6))
        .child(
            div()
                .size(px(desktop::STATUS_DOT))
                .rounded_full()
                .bg(rgb(palette.warning())),
        )
        .child(
            div()
                .mono()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(type_scale::MICRO))
                .text_color(rgb(palette.secondary))
                .child("Reconnecting"),
        )
        .into_any_element()
}

/// Asks for another frame once this one is drawn: the window ignores a notification that a view
/// makes while it is being drawn.
fn notify_after_draw(cx: &mut Context<Workbench>) {
    let workbench = cx.entity();
    cx.defer(move |cx| workbench.update(cx, |_, cx| cx.notify()));
}

#[cfg(test)]
mod tests {
    use super::open_pane_entries;

    #[test]
    fn the_plus_menu_offers_only_the_kinds_the_desktop_client_draws() {
        let entries = open_pane_entries();
        let ids: Vec<&str> = entries.iter().map(|(id, _, _)| *id).collect();
        if soyeht_webview::supported() {
            assert_eq!(
                ids,
                [
                    "terminal",
                    "editor",
                    "web",
                    "text",
                    "presentation",
                    "screenplay"
                ]
            );
        } else {
            assert_eq!(
                ids,
                ["terminal", "editor", "text", "presentation", "screenplay"]
            );
        }
        // Diff has no pane here, and a web pane has a row only where it has a page to draw.
        assert!(ids.iter().all(|id| *id != "diff"));
    }
}
