//! The banner of a file that changed on disk while a draft of it was open, in the editor pane and
//! in the writing pane: what happened, the person's two choices, and the question before the disk
//! version replaces the draft. Nothing is chosen until a button is pressed: F6 takes the keyboard
//! from the text to the buttons, and Enter in the text stays the text's.

use super::{
    cards::{Role, button},
    editor::strip,
    pane_questions::close_question_strip,
    prelude::*,
    ui::{hint, pressable},
};
use crate::theme::{Palette, control, glyph, space};
use gpui::{FocusHandle, KeyDownEvent, Window, transparent_black};
use soyeht_client::{
    editor::{ConflictView, Shown},
    pane_close::Closing,
};
use soyeht_protocol::{
    FileConflictChoice,
    client_policy::{
        EDITOR_CONFLICT, EDITOR_CONFLICT_KEEP_DRAFT, EDITOR_CONFLICT_NOT_TAKEN,
        EDITOR_CONFLICT_USE_DISK, EDITOR_CONFLICT_WAITING,
    },
};

/// The key that takes the keyboard from a text to the choices of its conflict, and back.
const CHOICES_KEY: &str = "f6";

/// What the question before the disk version says of the draft.
const USE_DISK_MESSAGE: &str = "Your draft leaves this window. It is kept in the file's local history, which this app does not show.";

/// The keyboard handles of the buttons a conflict draws in a pane. Each button has its own, so
/// that one which goes never leaves the keyboard on the one that takes its place: a second Enter
/// presses nothing the person did not go to.
#[derive(Clone)]
pub(crate) struct ConflictKeys {
    keep: FocusHandle,
    disk: FocusHandle,
    cancel: FocusHandle,
    confirm: FocusHandle,
}

impl ConflictKeys {
    fn new(cx: &mut Context<Workbench>) -> Self {
        Self {
            keep: cx.focus_handle(),
            disk: cx.focus_handle(),
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
        }
    }

    /// The two buttons on screen, the one that keeps the draft first.
    fn drawn(&self, asking: bool) -> [&FocusHandle; 2] {
        if asking {
            [&self.cancel, &self.confirm]
        } else {
            [&self.keep, &self.disk]
        }
    }

    pub(crate) fn has(&self, handle: &FocusHandle) -> bool {
        [&self.keep, &self.disk, &self.cancel, &self.confirm].contains(&handle)
    }
}

/// A button the keyboard can be on: a ring of the accent says that it is.
pub(super) fn keyboard_button(
    button: gpui::Stateful<Div>,
    (handle, selector): (&FocusHandle, &'static str),
    palette: &'static Palette,
) -> gpui::Stateful<Div> {
    button
        .border(px(control::FOCUS_WIDTH))
        .border_color(transparent_black())
        .track_focus(handle)
        .focus(|style| style.border_color(rgb(palette.accent)))
        .debug_selector(move || selector.to_owned())
}

impl Workbench {
    /// The banner of the pane's file, when it is in a conflict.
    pub(super) fn conflict_banner(
        &mut self,
        pane_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.state.editors.file_of_pane(pane_id)?.conflict()?;
        let keys = self
            .panes
            .of(pane_id)
            .conflict_keys
            .get_or_insert_with(|| ConflictKeys::new(cx))
            .clone();
        let content = match &view.asked {
            Some(_) => use_disk_question(pane_id, view.shown.clone(), &keys, palette, cx),
            None => choices(pane_id, &view, &keys, palette, cx),
        };
        let owner = pane_id.to_owned();
        Some(
            div()
                .id(id("conflict", pane_id))
                .flex_none()
                .on_key_down(cx.listener(move |this, event, window, cx| {
                    this.conflict_key(&owner, event, window, cx);
                }))
                .child(content)
                .into_any_element(),
        )
    }

    /// Makes the choice on the texts `shown`, and gives the keyboard back to the
    /// text: what is typed while the choice is on its way waits for it.
    fn choose_text(
        &mut self,
        pane_id: &str,
        keep: FileConflictChoice,
        shown: Shown,
        cx: &mut Context<Self>,
    ) {
        let effects = self
            .state
            .editors
            .file_of_pane_mut(pane_id)
            .map(|file| file.choose(keep, shown))
            .unwrap_or_default();
        self.run_effects(effects);
        self.return_to_text(pane_id, cx);
    }

    /// Asks before the disk version is used, with the keyboard on the answer that keeps the
    /// draft.
    fn ask_for_disk(&mut self, pane_id: &str, shown: &str, cx: &mut Context<Self>) {
        let Some(file) = self.state.editors.file_of_pane_mut(pane_id) else {
            return;
        };
        file.ask_for_disk(shown);
        self.state.focus_pane(pane_id);
        self.announce_focus();
        let keys = self.panes.of(pane_id).conflict_keys.as_ref();
        self.field_request = keys.map(|keys| keys.cancel.clone());
        cx.notify();
    }

    fn drop_question(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if let Some(file) = self.state.editors.file_of_pane_mut(pane_id) {
            file.drop_question();
        }
        self.return_to_text(pane_id, cx);
    }

    fn return_to_text(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        self.state.focus_pane(pane_id);
        self.announce_focus();
        self.focus_request = Some(pane_id.to_owned());
        cx.notify();
    }

    /// A key while one of the banner's buttons has the keyboard. Enter and Space press the
    /// button, which GPUI does; Tab and the arrows go to the other one; Escape and F6 return to
    /// the text, leaving the conflict as it is.
    fn conflict_key(
        &mut self,
        pane_id: &str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        match event.keystroke.key.as_str() {
            "tab" | "left" | "right" => {
                let asking = self.question_is_open(pane_id);
                let Some(keys) = self
                    .panes
                    .get(pane_id)
                    .and_then(|ui| ui.conflict_keys.as_ref())
                else {
                    return;
                };
                let [first, second] = keys.drawn(asking);
                let next = if first.is_focused(window) {
                    second
                } else {
                    first
                };
                window.focus(next, cx);
                cx.notify();
            }
            "escape" | CHOICES_KEY => self.drop_question(pane_id, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn question_is_open(&self, pane_id: &str) -> bool {
        self.state
            .editors
            .file_of_pane(pane_id)
            .and_then(|file| file.conflict())
            .is_some_and(|view| view.asked.is_some())
    }

    /// F6 while a text with a conflict has the keyboard: the keyboard goes to the choice that
    /// keeps the draft, or to "Cancel" while the question is open. It chooses nothing. Returns
    /// whether the key was for this.
    pub(crate) fn focus_conflict_choices(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key != CHOICES_KEY || event.keystroke.modifiers.modified() {
            return false;
        }
        let Some(pane_id) = self.text_with_keyboard(window, cx) else {
            return false;
        };
        let in_conflict = self
            .state
            .editors
            .file_of_pane(&pane_id)
            .is_some_and(|file| file.conflict().is_some_and(|view| view.offered));
        let asking = self.question_is_open(&pane_id);
        let Some(keys) = self
            .panes
            .get(&pane_id)
            .and_then(|ui| ui.conflict_keys.as_ref())
            .filter(|_| in_conflict)
        else {
            return false;
        };
        window.focus(keys.drawn(asking)[0], cx);
        cx.notify();
        true
    }

    /// Called at the start of each frame: a button of a conflict that is gone, or of a pane that
    /// is no longer in front, does not keep the keyboard. It goes back to the pane in front.
    pub(crate) fn settle_conflict_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        let Some(pane_id) = self.panes.with_conflict_key(&focused).map(str::to_owned) else {
            return;
        };
        let front = self.state.focused_pane().map(|pane| pane.pane_id.clone());
        let asked = self
            .state
            .editors
            .file_of_pane(&pane_id)
            .and_then(|file| file.conflict())
            .map(|view| view.asked.is_some());
        let drawn = front.as_ref() == Some(&pane_id)
            && asked
                .zip(self.panes.get(&pane_id))
                .is_some_and(|(asked, ui)| {
                    ui.conflict_keys
                        .as_ref()
                        .is_some_and(|keys| keys.drawn(asked).contains(&&focused))
                });
        if !drawn && let Some(front) = front {
            self.focus_input(&front, window, cx);
        }
    }
}

/// The sign, what happened, and what the person is told of it, one line under the other.
fn words(palette: &Palette, lines: Vec<AnyElement>) -> Div {
    row()
        .items_start()
        .gap(px(space::X8))
        .child(icon(Icon::Alert, glyph::CHEVRON, palette.danger()))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .child(EDITOR_CONFLICT)
                .children(lines),
        )
}

fn banner(palette: &Palette) -> Div {
    strip(palette)
        .flex_col()
        .items_stretch()
        .gap(px(space::X6))
        .debug_selector(|| "conflict-banner".to_owned())
}

/// What happened, that nothing is saved until the person chooses, why the last choice was not
/// made, and the two choices. An engine that takes no choice is said so in place of them.
fn choices(
    pane_id: &str,
    view: &ConflictView,
    keys: &ConflictKeys,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let line = |text: &'static str, color: u32| {
        div().text_color(rgb(color)).child(text).into_any_element()
    };
    if !view.offered {
        let not_taken = line(EDITOR_CONFLICT_NOT_TAKEN, palette.warning());
        return banner(palette)
            .child(words(palette, vec![not_taken]))
            .into_any_element();
    }
    let enabled = !view.sending;
    let (owner, shown) = (pane_id.to_owned(), view.shown.clone());
    let keep = keyboard_button(
        button(
            id("conflict-keep", pane_id),
            Role::Secondary,
            EDITOR_CONFLICT_KEEP_DRAFT,
            palette,
        ),
        (&keys.keep, "conflict-keep-draft"),
        palette,
    )
    .tooltip(hint("F6 from the text", palette));
    let keep = pressable(keep, enabled, cx, move |this, cx| {
        this.choose_text(&owner, FileConflictChoice::Draft, shown.clone(), cx);
    });
    let (owner, shown) = (pane_id.to_owned(), view.shown.disk_revision.clone());
    let disk = keyboard_button(
        button(
            id("conflict-disk", pane_id),
            Role::Secondary,
            EDITOR_CONFLICT_USE_DISK,
            palette,
        ),
        (&keys.disk, "conflict-use-disk"),
        palette,
    )
    .tooltip(hint("F6 from the text", palette));
    let disk = pressable(disk, enabled, cx, move |this, cx| {
        this.ask_for_disk(&owner, &shown, cx);
    });
    // While a choice is on its way the person has chosen, so nothing says they have not.
    let waiting = enabled.then(|| line(EDITOR_CONFLICT_WAITING, palette.secondary));
    let trouble = view.trouble.map(|trouble| {
        div()
            .debug_selector(|| "conflict-trouble".to_owned())
            .child(line(trouble, palette.warning()))
            .into_any_element()
    });
    banner(palette)
        .child(words(palette, waiting.into_iter().chain(trouble).collect()))
        .child(
            row()
                .justify_end()
                .flex_wrap()
                .gap(px(space::X8))
                .child(keep)
                .child(disk),
        )
        .into_any_element()
}

/// The question before the disk version replaces the draft, asked as closing a pane asks. No,
/// which the keyboard starts on, leaves the conflict as it is.
fn use_disk_question(
    pane_id: &str,
    shown: Shown,
    keys: &ConflictKeys,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let owner = pane_id.to_owned();
    close_question_strip(
        &format!("conflict-{pane_id}"),
        &Closing::Confirm {
            title: format!("{EDITOR_CONFLICT_USE_DISK}?"),
            message: USE_DISK_MESSAGE.to_owned(),
            confirm_title: EDITOR_CONFLICT_USE_DISK.to_owned(),
        },
        Some([
            (keys.cancel.clone(), "conflict-cancel"),
            (keys.confirm.clone(), "conflict-confirm"),
        ]),
        palette,
        cx,
        move |this, yes, cx| match yes {
            true => this.choose_text(&owner, FileConflictChoice::Disk, shown.clone(), cx),
            false => this.drop_question(&owner, cx),
        },
    )
}

#[cfg(test)]
mod tests;
