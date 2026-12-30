//! "Uninstall Soyeht…" (ADR 0118): the block of the Setup page and the sheet that asks what to do
//! with the data. The words are the shared client policy's, which the Mac's sheet says too; what
//! the buttons do is `uninstall_ui`. Removing the data is not the primary answer, and the project
//! folders go only when the person ticks them.

use super::{
    cards::Role, conflict::keyboard_button, preferences::hairline_button, prelude::*, sheet,
    ui::section,
};
use crate::{
    theme::{Palette, desktop, pane_interior, space, type_scale},
    uninstall_ui,
};
use gpui::{Div, FocusHandle, Stateful};
use soyeht_client::uninstall::{Projects, Uninstall};
use soyeht_protocol::client_policy::{
    CANCEL, UNINSTALL_DELETE, UNINSTALL_DELETE_PROJECTS, UNINSTALL_DELETE_PROJECTS_NOTE,
    UNINSTALL_DELETE_SUMMARY, UNINSTALL_HEADING, UNINSTALL_KEEP, UNINSTALL_KEEP_SUMMARY,
    UNINSTALL_MENU, UNINSTALL_PROJECTS_COUNT, UNINSTALL_PROJECTS_KEPT, UNINSTALL_SECTION_SUMMARY,
    UNINSTALL_SESSIONS_COUNT, UNINSTALL_SUMMARY, UNINSTALL_TITLE,
};

/// What the person pressed in the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Cancel,
    ToggleProjects,
    Answer { delete_data: bool },
}

/// The block of the Setup page, when this copy of the app can be removed from here.
pub(super) fn block(
    state: &Uninstall,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
) -> Option<Div> {
    state.available().then(|| {
        let open = hairline_button(palette, "uninstall-open".into(), None, UNINSTALL_MENU)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| uninstall_ui::ask(this, cx)));
        section(palette, UNINSTALL_HEADING, UNINSTALL_SECTION_SUMMARY).child(row().child(open))
    })
}

fn sentence(text: impl Into<SharedString>, color: u32) -> Div {
    ui_text(FontWeight::NORMAL, type_scale::CONTROL)
        .text_color(rgb(color))
        .child(text.into())
}

/// Focus handles for the controls of the uninstall question sheet.
#[derive(Clone)]
pub(crate) struct UninstallKeys {
    pub(crate) projects: FocusHandle,
    pub(crate) cancel: FocusHandle,
    pub(crate) delete: FocusHandle,
    pub(crate) keep: FocusHandle,
}

impl UninstallKeys {
    pub(crate) fn new<V: 'static>(cx: &mut Context<V>) -> Self {
        Self {
            projects: cx.focus_handle(),
            cancel: cx.focus_handle(),
            delete: cx.focus_handle(),
            keep: cx.focus_handle(),
        }
    }

    pub(crate) fn owns(&self, handle: &FocusHandle) -> bool {
        self.projects == *handle
            || self.cancel == *handle
            || self.delete == *handle
            || self.keep == *handle
    }

    /// The enabled controls of the sheet, in the order they are drawn.
    pub(crate) fn buttons(&self, state: &Uninstall) -> Vec<FocusHandle> {
        let mut buttons = Vec::new();
        if state.asks() && !state.busy() && state.projects().is_some() {
            buttons.push(self.projects.clone());
        }
        buttons.push(self.cancel.clone());
        if state.asks() && !state.busy() {
            buttons.push(self.delete.clone());
            buttons.push(self.keep.clone());
        }
        buttons
    }
}

/// The sheet while the question is open, drawn over the whole window. `act` carries what the
/// person pressed to the view that holds `state`.
pub(super) fn question<V: 'static>(
    palette: &'static Palette,
    cx: &mut Context<V>,
    state: &Uninstall,
    sessions: usize,
    window: (f32, f32),
    keys: &UninstallKeys,
    act: fn(&mut V, Act, &mut Context<V>),
) -> Option<AnyElement> {
    let extent = super::trust_prompt::sheet_extent(window);
    if !state.shown() {
        return None;
    }
    let busy = state.busy();
    let press =
        |act_of: Act| cx.listener(move |this: &mut V, _: &ClickEvent, _, cx| act(this, act_of, cx));
    let keyed = |control: Stateful<Div>, handle, selector: &'static str| {
        if busy {
            control.debug_selector(move || selector.into())
        } else {
            keyboard_button(control, (handle, selector), palette)
        }
    };
    let answer = |key: &'static str, label: &'static str, role, delete_data, handle| {
        let button = sheet::role_button(palette, key.into(), role);
        keyed(button, handle, key)
            .when(busy, |button| {
                button.opacity(pane_interior::DISABLED_OPACITY)
            })
            .when(!busy, |button| {
                button
                    .active(|style| style.opacity(pane_interior::PRESSED_OPACITY))
                    .on_click(press(Act::Answer { delete_data }))
            })
            .child(label)
    };
    let close = close_button("uninstall-close", palette).on_click(press(Act::Cancel));
    let back = keyboard_button(
        sheet::role_button(palette, "uninstall-cancel".into(), Role::Secondary),
        (&keys.cancel, "uninstall-cancel"),
        palette,
    )
    .child(CANCEL)
    .on_click(press(Act::Cancel));
    let mut footer = sheet::footer().child(back);
    let mut card = sheet::panel(palette, "uninstall", extent).child(sheet::header(
        palette,
        UNINSTALL_TITLE,
        UNINSTALL_SUMMARY,
        close,
    ));
    if state.asks() {
        let ending = (sessions > 0).then(|| {
            let text = format!("{UNINSTALL_SESSIONS_COUNT} {sessions}");
            sentence(text, palette.ink).debug_selector(|| "uninstall-sessions".into())
        });
        card = card
            .children(ending)
            .child(sentence(UNINSTALL_KEEP_SUMMARY, palette.secondary))
            .child(sentence(UNINSTALL_DELETE_SUMMARY, palette.secondary));
        if let Some(projects) = state.projects() {
            let choice = keyed(
                choice(palette, state.deletes_projects(), busy),
                &keys.projects,
                "uninstall-projects",
            )
            .when(!busy, |row| row.on_click(press(Act::ToggleProjects)));
            card = card
                .children(projects_lines(palette, projects))
                .child(choice);
            if state.deletes_projects() {
                card = card.child(sentence(UNINSTALL_DELETE_PROJECTS_NOTE, palette.warning()));
            }
        }
        card = card.children(
            state
                .afterwards()
                .map(|note| sentence(note, palette.secondary)),
        );
        footer = footer
            .child(answer(
                "uninstall-delete",
                UNINSTALL_DELETE,
                Role::Destructive,
                true,
                &keys.delete,
            ))
            .child(answer(
                "uninstall-keep",
                UNINSTALL_KEEP,
                Role::Primary,
                false,
                &keys.keep,
            ));
    }
    let message = state.message().map(|(text, problem)| {
        sentence(
            text.into_owned(),
            if problem {
                palette.warning()
            } else {
                palette.secondary
            },
        )
    });
    Some(
        sheet::centered_layer(palette)
            .id("uninstall-overlay")
            .occlude()
            .child(card.children(message).child(footer))
            .into_any_element(),
    )
}

/// Where the project folders are, and how many there are.
fn projects_lines(palette: &Palette, projects: &Projects) -> [Div; 3] {
    [
        sentence(UNINSTALL_PROJECTS_KEPT, palette.secondary),
        sentence(projects.path.clone(), palette.ink),
        sentence(
            format!("{UNINSTALL_PROJECTS_COUNT} {}", projects.folders),
            palette.secondary,
        ),
    ]
}

/// The box that takes the project folders with the data, unticked until the person ticks it.
fn choice(palette: &'static Palette, ticked: bool, disabled: bool) -> gpui::Stateful<Div> {
    let mark = row()
        .flex_none()
        .justify_center()
        .size(px(desktop::CHECKBOX_SIDE))
        .rounded(px(desktop::CHECKBOX_RADIUS))
        .border_1()
        .border_color(rgb(palette.ink))
        .when(ticked, |mark| {
            mark.child(icon(Icon::Check, desktop::INLINE_GLYPH, palette.ink))
        });
    row()
        .id("uninstall-projects")
        .debug_selector(|| "uninstall-projects".into())
        .gap(px(space::X10))
        .when(disabled, |row| row.opacity(pane_interior::DISABLED_OPACITY))
        .when(!disabled, |row| row.cursor_pointer().own_press())
        .child(mark)
        .child(sentence(UNINSTALL_DELETE_PROJECTS, palette.ink))
}

#[cfg(test)]
mod tests;
