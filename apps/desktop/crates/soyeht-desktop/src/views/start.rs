//! "Start with an agent": the Mac's new-pane sheet in one card. A message line on top, and under
//! it the folder, the agent and the round start button, as the composer lays its controls out.
//! The rules are `soyeht_client::new_agent`; the flow is `start_flow`.

use super::{
    cards::Role,
    composer::{ControlChip, card_frame, composer_max_height},
    conflict::keyboard_button,
    harness_menu::{Pick, Picker},
    menus,
    sheet::role_button,
    ui::{
        PaneScroll, caption, folder_refusal_line, folder_row, icon, logo, pane_card_shell,
        pressable, question, row, ui_text,
    },
};
use crate::assets::{self, Icon};
use crate::{
    composer_field::focus_on_press,
    open_menu::Menu,
    theme::{Palette, composer, desktop, space, type_scale},
    workbench::Workbench,
};
use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, Focusable, FontWeight, SharedString,
    StatefulInteractiveElement, div, px, rgb,
};
use gpui::{InteractiveElement, IntoElement, ParentElement, Styled};
use soyeht_client::{Connection, machines::scrub, new_agent::NewAgent, state::name_of};
use std::rc::Rc;

const DETAIL: &str = "Pick a folder and an agent, then describe it. An app, a presentation, a \
                      study, a script: the agent works in the folder.";

/// Focus handles for the controls of the "Start with an agent" form.
#[derive(Clone)]
pub(crate) struct StartKeys {
    pub(crate) folder: FocusHandle,
    pub(crate) agent: FocusHandle,
    pub(crate) start: FocusHandle,
    pub(crate) cancel: FocusHandle,
    /// Whether the open menu of a chip was opened with the keyboard, which gets the chip back.
    pub(crate) menu_by_key: bool,
}

impl StartKeys {
    pub(crate) fn owns(&self, handle: &FocusHandle) -> bool {
        self.folder == *handle
            || self.agent == *handle
            || self.start == *handle
            || self.cancel == *handle
    }
}

impl Workbench {
    pub(crate) fn start_keys(&mut self, cx: &mut Context<Self>) -> StartKeys {
        self.start_keys
            .get_or_insert_with(|| StartKeys {
                folder: cx.focus_handle(),
                agent: cx.focus_handle(),
                start: cx.focus_handle(),
                cancel: cx.focus_handle(),
                menu_by_key: false,
            })
            .clone()
    }

    /// Controls of the "Start with an agent" form in drawn order, omitting a disabled Start button.
    pub(crate) fn start_ring(&mut self, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        let Some(field) = self
            .start
            .as_ref()
            .filter(|start| start.shown)
            .map(|start| start.field.focus_handle(cx))
        else {
            return Vec::new();
        };
        let can_start = self.state.connection == Connection::Connected
            && self
                .start_form_now(cx)
                .is_some_and(|form| form.blocker(self.state.harnesses()).is_none());
        let keys = self.start_keys(cx);
        let mut ring = vec![field, keys.folder, keys.agent];
        if can_start {
            ring.push(keys.start);
        }
        ring.push(keys.cancel);
        ring
    }

    pub(super) fn start_form(
        &mut self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let form = self.start_form_now(cx)?;
        let (field, scroll) = {
            let start = self.start.as_ref()?;
            (start.field.clone(), start.scroll.clone())
        };
        let keys = self.start_keys(cx);
        let field_scroll = field.update(cx, |field, _| {
            field.style(palette, "Describe what you want to make");
            field.scroll_handle()
        });
        let blocker = form.blocker(self.state.harnesses());
        let can_start = self.state.connection == Connection::Connected && blocker.is_none();
        let (folder, agent) = self.start_chips(&form, &keys, palette, cx);
        // Another machine's form names it, and with no folder says why none can be chosen.
        let machine = (!self.machines.in_view_is_local())
            .then(|| SharedString::from(scrub(&self.machines.in_view_name())));
        let refusal = self.folder_refusal();
        let card = focus_on_press(
            card_frame(palette)
                .debug_selector(|| "start-card".to_owned())
                .w_full()
                .max_w(px(desktop::START_FORM_WIDTH)),
            &field,
        )
        .child(
            div()
                .id("start-prompt-scroll")
                .min_h(px(desktop::START_PROMPT_MIN_HEIGHT))
                .max_h(px(composer_max_height()))
                .pane_scroll_overflow(&field_scroll)
                .child(field),
        )
        .child(
            row()
                .min_w_0()
                .gap(px(composer::CONTROL_SPACING))
                .child(folder)
                .children(machine.map(|name| {
                    let selector = format!("start-machine-{name}");
                    caption(palette)
                        .debug_selector(move || selector)
                        .min_w_0()
                        .max_w(px(desktop::CHIP_MAX_WIDTH))
                        .truncate()
                        .child(name)
                }))
                .child(agent)
                .child(div().flex_1())
                .child(caption(palette).flex_none().child("Enter"))
                .child(start_button(can_start, &keys.start, palette, cx)),
        );
        let note = match refusal.filter(|_| form.directory.is_empty()) {
            Some(words) => folder_refusal_line(palette, words),
            None => caption(palette)
                .debug_selector(|| "start-note".to_owned())
                .child(SharedString::from(
                    blocker.map_or("Enter starts. Shift+Enter adds a line.", |blocker| {
                        blocker.explanation()
                    }),
                )),
        };
        let cancel = pressable(
            keyboard_button(
                row().id("start-cancel").flex_none().cursor_pointer(),
                (&keys.cancel, "start-cancel"),
                palette,
            ),
            true,
            cx,
            |this, cx| this.close_start(cx),
        )
        .child(
            ui_text(FontWeight::SEMIBOLD, type_scale::SMALL)
                .text_color(rgb(palette.secondary))
                .child("Cancel"),
        );
        let footer = row()
            .w_full()
            .max_w(px(desktop::START_FORM_WIDTH))
            .justify_between()
            .gap(px(space::X12))
            // The note takes the room there is: without it GPUI keeps the width of its first measure,
            // which can be one letter.
            .child(note.flex_1().min_w_0())
            .child(cancel);
        let content = question(palette, "What do you want to make?", DETAIL)
            .w_full()
            .min_w_0()
            .min_h_full()
            .py(px(space::X12))
            .child(card)
            .child(footer);
        Some(
            pane_card_shell(palette)
                .debug_selector(|| "start-pane".to_owned())
                .child(
                    div()
                        .id("start-scroll")
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .pane_scroll_y()
                        .track_scroll(&scroll)
                        .child(content),
                )
                .into_any_element(),
        )
    }

    /// The folder chip, with the folders to start in, and the agent chip, with the agents
    /// installed on this machine grouped by how ready they are.
    fn start_chips(
        &mut self,
        form: &NewAgent,
        keys: &StartKeys,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let tall = desktop::SWITCH_POPOVER_MAXIMUM_HEIGHT;
        let folder_popup = self.menus.is_open(&Menu::StartFolder).then(|| {
            let choose = folder_row(palette, self.folder_refusal(), || {
                let row = menus::item(palette, "start-folder-choose", "Choose folder\u{2026}");
                menus::on_pick(row, cx, Workbench::choose_start_folder).into_any_element()
            });
            let mut rows = vec![choose];
            rows.extend(menus::folder_rows(
                ("start-folder", &form.directory),
                palette,
                self.state.recent_folders(),
                cx,
                Workbench::set_start_folder,
            ));
            (menus::list(rows), tall)
        });
        let agent_popup = self.menus.is_open(&Menu::StartAgent).then(|| {
            let pick: Pick = Rc::new(|this, harness, cx| this.set_start_harness(harness, cx));
            let picker = Picker {
                chosen: Some(form.harness.as_str()),
                ..Picker::default()
            };
            (
                menus::list(self.harness_rows(picker, palette, &pick, cx)),
                tall,
            )
        });
        let folder_name = match form.directory.as_str() {
            "" => "Choose folder".to_owned(),
            directory => name_of(directory),
        };
        let agent_name = self
            .state
            .harness_name(&form.harness)
            .unwrap_or("Choose agent");
        let agent_mark = assets::logo_path(&form.harness)
            .map(|path| logo(path, composer::HARNESS_LOGO_SIZE, palette.ink).into_any_element());
        let folder = ControlChip {
            key: "start-folder-chip".into(),
            label: &folder_name,
            emphasized: false,
            leading: Some(
                icon(Icon::Folder, composer::ICON_SIZE, palette.secondary).into_any_element(),
            ),
            enabled: true,
            menu: Menu::StartFolder,
            popup: folder_popup,
        };
        let agent = ControlChip {
            key: "start-agent-chip".into(),
            label: agent_name,
            emphasized: true,
            leading: agent_mark,
            enabled: true,
            menu: Menu::StartAgent,
            popup: agent_popup,
        };
        let folder = start_chip(
            "start-folder-key",
            &keys.folder,
            Menu::StartFolder,
            folder.build(palette, cx),
            palette,
            cx,
        );
        let agent = start_chip(
            "start-agent-key",
            &keys.agent,
            Menu::StartAgent,
            agent.build(palette, cx),
            palette,
            cx,
        );
        (folder, agent)
    }
}

/// Wraps a chip of the start form so Tab reaches it and Enter or Space opens its menu.
fn start_chip(
    key: &'static str,
    handle: &FocusHandle,
    menu: Menu,
    inner: AnyElement,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    keyboard_button(
        div().id(key).flex().min_w_0().child(inner),
        (handle, key),
        palette,
    )
    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
        if matches!(event, ClickEvent::Keyboard(_)) {
            this.toggle_menu(menu.clone(), cx);
            if let Some(keys) = &mut this.start_keys {
                keys.menu_by_key = this.menus.is_open(&menu);
            }
        }
    }))
    .into_any_element()
}

/// The button that starts the agent: the one primary button of the stage, dimmed while the form is
/// not ready.
fn start_button(
    enabled: bool,
    handle: &FocusHandle,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let button = role_button(palette, "start-agent".into(), Role::Primary).flex_none();
    let button = if enabled {
        keyboard_button(button, (handle, "start-agent"), palette)
    } else {
        button.debug_selector(|| "start-agent".to_owned())
    };
    pressable(button, enabled, cx, |this, cx| this.submit_start(cx))
        .child("Start")
        .into_any_element()
}
