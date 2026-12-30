//! The banner of a file that changed on disk while a draft of it was open, in the editor pane and
//! in the writing pane: what happened, the disk version on request (`conflict/disk.rs`), the
//! person's two choices, and the question before the disk version replaces the draft. Nothing is
//! chosen until a button is pressed: F6 takes the keyboard from the text to the buttons, and
//! Enter in the text stays the text's.

mod disk;

use super::{
    cards::{Role, button},
    editor::{alert_words, strip},
    pane_questions::close_question_strip,
    prelude::*,
    ui::{hint, pressable},
};
use crate::{
    agent_keys::{plain_key, step_focus},
    theme::{Palette, control, space},
    workbench::approval::Approval,
};
use gpui::{FocusHandle, KeyDownEvent, UniformListScrollHandle, Window, transparent_black};
use soyeht_client::{
    editor::{ConflictView, DiskView, EditorFile, Shown},
    pane_close::Closing,
};
use soyeht_protocol::{
    FileConflictChoice,
    client_policy::{
        EDITOR_CONFLICT, EDITOR_CONFLICT_COMPARE, EDITOR_CONFLICT_KEEP_DRAFT,
        EDITOR_CONFLICT_NOT_TAKEN, EDITOR_CONFLICT_USE_DISK, EDITOR_CONFLICT_WAITING,
    },
};

pub(super) use disk::disk_view;

/// The key that takes the keyboard from a text to the choices of its conflict, and back.
const CHOICES_KEY: &str = "f6";

/// What the question before the disk version says of the draft.
const USE_DISK_MESSAGE: &str = "Your draft leaves this window. It is kept in the file's local history, which this app does not show.";

/// The keyboard handles of what a conflict draws in a pane. Each button has its own, so that one
/// which goes never leaves the keyboard on the one that takes its place: a second Enter presses
/// nothing the person did not go to.
#[derive(Clone)]
pub(crate) struct ConflictKeys {
    compare: FocusHandle,
    keep: FocusHandle,
    disk: FocusHandle,
    cancel: FocusHandle,
    confirm: FocusHandle,
    /// The lines of the disk text, and the buttons around them.
    text: FocusHandle,
    back: FocusHandle,
    earlier: FocusHandle,
    later: FocusHandle,
    again: FocusHandle,
    /// Where the lines of the disk text are scrolled to.
    scroll: UniformListScrollHandle,
}

impl ConflictKeys {
    fn new(cx: &mut Context<Workbench>) -> Self {
        Self {
            compare: cx.focus_handle(),
            keep: cx.focus_handle(),
            disk: cx.focus_handle(),
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
            text: cx.focus_handle(),
            back: cx.focus_handle(),
            earlier: cx.focus_handle(),
            later: cx.focus_handle(),
            again: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// The buttons of the banner on screen, in the order they are drawn.
    fn banner_buttons(&self, view: &ConflictView) -> Vec<&FocusHandle> {
        if view.asked.is_some() {
            return vec![&self.cancel, &self.confirm];
        }
        let compare = (!view.comparing).then_some(&self.compare);
        let choices = view.offered.then_some([&self.keep, &self.disk]);
        compare
            .into_iter()
            .chain(choices.into_iter().flatten())
            .collect()
    }

    /// The buttons of the view of the disk text on screen, in the order they are drawn.
    fn view_buttons(&self, view: &DiskView) -> Vec<&FocusHandle> {
        let around = [
            (true, &self.back),
            (view.earlier, &self.earlier),
            (view.later, &self.later),
            (view.failure.is_some(), &self.again),
        ];
        around
            .into_iter()
            .filter_map(|(drawn, handle)| drawn.then_some(handle))
            .collect()
    }

    /// The button the keyboard goes to from a text: the question's "Cancel", the choice that
    /// keeps the draft, else, of an engine that takes no choice, the disk version.
    fn first_choice(&self, view: &ConflictView) -> Option<&FocusHandle> {
        if view.asked.is_some() {
            Some(&self.cancel)
        } else if view.offered {
            Some(&self.keep)
        } else {
            (!view.comparing).then_some(&self.compare)
        }
    }

    pub(crate) fn has(&self, handle: &FocusHandle) -> bool {
        [
            &self.compare,
            &self.keep,
            &self.disk,
            &self.cancel,
            &self.confirm,
            &self.text,
            &self.back,
            &self.earlier,
            &self.later,
            &self.again,
        ]
        .contains(&handle)
    }
}

/// The handles of the pane's conflict, made when first asked for.
fn keys_of(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) -> ConflictKeys {
    this.panes
        .of(pane_id)
        .conflict_keys
        .get_or_insert_with(|| ConflictKeys::new(cx))
        .clone()
}

/// A button the keyboard can be on: a ring of the accent says that it is.
pub(crate) fn keyboard_button(
    button: gpui::Stateful<Div>,
    (handle, selector): (&FocusHandle, &'static str),
    palette: &'static Palette,
) -> gpui::Stateful<Div> {
    button
        .border(px(control::FOCUS_WIDTH))
        .border_color(transparent_black())
        .track_focus(handle)
        .focus(|style| style.border_color(rgb(palette.accent)))
        .capture_key_down(|event, _, cx| {
            if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
            }
        })
        .debug_selector(move || selector.to_owned())
}

/// A keyboard-focusable button of an approval card: Enter or Space answers only when the key went
/// down fresh after the card armed, and was not held or interrupted before release.
pub(crate) fn approval_button(
    button: gpui::Stateful<Div>,
    (handle, selector): (&FocusHandle, &'static str),
    (target, option): (Approval, String),
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    on_answer: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> gpui::Stateful<Div> {
    let (down_target, down_opt) = (target.clone(), option.clone());
    let button = button.capture_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
        if matches!(event.keystroke.key.as_str(), "enter" | "space")
            && !this.approvals.key_down(
                &down_target,
                &down_opt,
                event.is_held,
                cx.background_executor().now(),
            )
        {
            cx.stop_propagation();
        }
    }));
    keyboard_button(button, (handle, selector), palette).on_click(cx.listener(
        move |this, event: &ClickEvent, _, cx| {
            if matches!(event, ClickEvent::Keyboard(_))
                && !this.approvals.take_key_press(&target, &option)
            {
                return;
            }
            on_answer(this, cx);
        },
    ))
}

/// The banner of the pane's file, when it is in a conflict.
pub(super) fn conflict_banner(
    this: &mut Workbench,
    (palette, pane_id): (&'static Palette, &str),
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let view = this.state.editors.file_of_pane(pane_id)?.conflict()?;
    let keys = keys_of(this, pane_id, cx);
    let banner = Banner {
        pane_id,
        keys,
        palette,
    };
    let content = match &view.asked {
        Some(_) => banner.use_disk_question(view.shown.clone(), cx),
        None => banner.choices(&view, cx),
    };
    let owner = pane_id.to_owned();
    Some(
        div()
            .id(id("conflict", pane_id))
            .flex_none()
            .on_key_down(cx.listener(move |this, event, window, cx| {
                conflict_key(this, (&owner, event), window, cx);
            }))
            .child(content)
            .into_any_element(),
    )
}

/// Makes the choice on the texts `shown`, and gives the keyboard back to the text: what is
/// typed while the choice is on its way waits for it.
fn choose_text(
    this: &mut Workbench,
    pane_id: &str,
    (keep, shown): (FileConflictChoice, Shown),
    cx: &mut Context<Workbench>,
) {
    let effects = this
        .state
        .editors
        .file_of_pane_mut(pane_id)
        .map(|file| file.choose(keep, shown))
        .unwrap_or_default();
    this.run_effects(effects);
    return_to_text(this, pane_id, cx);
}

/// Asks before the disk version is used, with the keyboard on the answer that keeps the draft.
fn ask_for_disk(this: &mut Workbench, pane_id: &str, shown: &str, cx: &mut Context<Workbench>) {
    let Some(file) = this.state.editors.file_of_pane_mut(pane_id) else {
        return;
    };
    file.ask_for_disk(shown);
    this.state.focus_pane(pane_id);
    this.announce_focus();
    let keys = this.panes.of(pane_id).conflict_keys.as_ref();
    this.field_request = keys.map(|keys| keys.cancel.clone());
    cx.notify();
}

fn drop_question(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    if let Some(file) = this.state.editors.file_of_pane_mut(pane_id) {
        file.drop_question();
    }
    return_to_text(this, pane_id, cx);
}

/// Gives the keyboard back to the text of the pane, or to the disk text while it stands there.
fn return_to_text(this: &mut Workbench, pane_id: &str, cx: &mut Context<Workbench>) {
    this.state.focus_pane(pane_id);
    this.announce_focus();
    if comparing(this, pane_id) {
        this.field_request = Some(keys_of(this, pane_id, cx).text);
    } else {
        this.focus_request = Some(pane_id.to_owned());
    }
    cx.notify();
}

/// A key while one of the banner's buttons has the keyboard. Enter and Space press the button,
/// which GPUI does; Tab and the arrows go to the others; Escape and F6 return to the text,
/// leaving the conflict as it is.
fn conflict_key(
    this: &mut Workbench,
    (pane_id, event): (&str, &KeyDownEvent),
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let Some(key) = plain_key(event) else {
        return;
    };
    match key {
        "tab" | "left" | "right" => {
            let back = key == "left" || (key == "tab" && event.keystroke.modifiers.shift);
            let Some((view, keys)) = drawn_conflict(this, pane_id) else {
                return;
            };
            step_focus(&keys.banner_buttons(&view), back, window, cx);
            cx.notify();
        }
        "escape" | CHOICES_KEY => drop_question(this, pane_id, cx),
        _ => return,
    }
    cx.stop_propagation();
}

fn conflict_of(this: &Workbench, pane_id: &str) -> Option<ConflictView> {
    this.state.editors.file_of_pane(pane_id)?.conflict()
}

/// Whether the disk text stands in place of the text of the pane.
fn comparing(this: &Workbench, pane_id: &str) -> bool {
    conflict_of(this, pane_id).is_some_and(|view| view.comparing)
}

/// The pane's conflict and the handles of its buttons, once it has both.
fn drawn_conflict(this: &Workbench, pane_id: &str) -> Option<(ConflictView, ConflictKeys)> {
    let keys = this.panes.get(pane_id)?.conflict_keys.clone()?;
    Some((conflict_of(this, pane_id)?, keys))
}

/// Puts the keyboard on the first choice of the pane's banner. Returns whether there is one.
fn focus_choices(
    this: &Workbench,
    (pane_id, window): (&str, &mut Window),
    cx: &mut Context<Workbench>,
) -> bool {
    let Some((view, keys)) = drawn_conflict(this, pane_id) else {
        return false;
    };
    let Some(choice) = keys.first_choice(&view) else {
        return false;
    };
    window.focus(choice, cx);
    cx.notify();
    true
}

/// F6 while a text with a conflict has the keyboard: the keyboard goes to the choice that keeps
/// the draft, or to "Cancel" while the question is open. It chooses nothing. Returns whether the
/// key was for this.
pub(crate) fn focus_conflict_choices(
    this: &Workbench,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> bool {
    if event.keystroke.key != CHOICES_KEY || event.keystroke.modifiers.modified() {
        return false;
    }
    let Some(pane_id) = this.text_with_keyboard(window, cx) else {
        return false;
    };
    focus_choices(this, (&pane_id, window), cx)
}

/// Called at the start of each frame: the keyboard is not left on something of a conflict that is
/// gone, or of a pane that is no longer in front, nor on a text the disk text stands in place of.
pub(super) fn settle_conflict_keys(
    this: &mut Workbench,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    crate::agent_keys::settle_agent_keys(this, window, cx);
    let Some(focused) = window.focused(cx) else {
        return;
    };
    let Some(front) = this.state.focused_pane().map(|pane| pane.pane_id.clone()) else {
        return;
    };
    let file = this.state.editors.file_of_pane(&front);
    let banner = file.and_then(|file| file.conflict());
    let view = file.and_then(EditorFile::disk_view);
    let keys = this
        .panes
        .get(&front)
        .and_then(|ui| ui.conflict_keys.clone());
    let on_screen = keys.as_ref().is_some_and(|keys| {
        let banner = banner.map_or_else(Vec::new, |banner| keys.banner_buttons(&banner));
        let view = view.as_ref().map_or_else(Vec::new, |view| {
            let mut drawn = keys.view_buttons(view);
            drawn.push(&keys.text);
            drawn
        });
        banner.contains(&&focused) || view.contains(&&focused)
    });
    if on_screen {
        return;
    }
    let of_a_conflict = this.panes.with_conflict_key(&focused).is_some();
    let tree_has_it = this
        .panes
        .get(&front)
        .is_some_and(|ui| ui.editor.tree_focused);
    match keys.filter(|_| view.is_some()) {
        Some(keys)
            if of_a_conflict || (!tree_has_it && focused == this.input_focus(&front, cx)) =>
        {
            window.focus(&keys.text, cx);
        }
        None if of_a_conflict => this.focus_input(&front, window, cx),
        _ => {}
    }
}

/// What the parts of one pane's banner are drawn with.
struct Banner<'a> {
    pane_id: &'a str,
    keys: ConflictKeys,
    palette: &'static Palette,
}

impl Banner<'_> {
    /// What happened, that nothing is saved until the person chooses, why the last choice was not
    /// made, and the two choices. An engine that takes no choice is said so in place of them.
    fn choices(&self, view: &ConflictView, cx: &mut Context<Workbench>) -> AnyElement {
        let (pane_id, keys, palette) = (self.pane_id, &self.keys, self.palette);
        let line = |text: &'static str, color: u32| {
            div().text_color(rgb(color)).child(text).into_any_element()
        };
        let compare = (!view.comparing).then(|| self.compare_button(view, cx));
        if !view.offered {
            let not_taken = line(EDITOR_CONFLICT_NOT_TAKEN, palette.warning());
            return banner(palette)
                .child(words(palette, vec![not_taken]))
                .children(compare.map(|compare| buttons().child(compare)))
                .into_any_element();
        }
        let enabled = !view.sending && !view.unread;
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
            choose_text(this, &owner, (FileConflictChoice::Draft, shown.clone()), cx);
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
            ask_for_disk(this, &owner, &shown, cx);
        });
        // While a choice is on its way the person has chosen, so nothing says they have not.
        let waiting = (!view.sending).then(|| line(EDITOR_CONFLICT_WAITING, palette.secondary));
        let trouble = view.trouble.map(|trouble| {
            div()
                .debug_selector(|| "conflict-trouble".to_owned())
                .child(line(trouble, palette.warning()))
                .into_any_element()
        });
        banner(palette)
            .child(words(palette, waiting.into_iter().chain(trouble).collect()))
            .child(buttons().children(compare).child(keep).child(disk))
            .into_any_element()
    }

    /// Shows the disk version in place of the text. It loses nothing, so it has the ink pill.
    fn compare_button(&self, view: &ConflictView, cx: &mut Context<Workbench>) -> AnyElement {
        let (pane_id, keys, palette) = (self.pane_id, &self.keys, self.palette);
        let owner = pane_id.to_owned();
        let compare = keyboard_button(
            button(
                id("conflict-compare", pane_id),
                Role::Primary,
                EDITOR_CONFLICT_COMPARE,
                palette,
            ),
            (&keys.compare, "conflict-compare"),
            palette,
        );
        let open = move |this: &mut Workbench, cx: &mut Context<Workbench>| {
            disk::open_disk(this, &owner, cx);
        };
        pressable(compare, !view.sending, cx, open).into_any_element()
    }

    /// The question before the disk version replaces the draft, asked as closing a pane asks. No,
    /// which the keyboard starts on, leaves the conflict as it is.
    fn use_disk_question(&self, shown: Shown, cx: &mut Context<Workbench>) -> AnyElement {
        let (pane_id, keys, palette) = (self.pane_id, &self.keys, self.palette);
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
                true => choose_text(this, &owner, (FileConflictChoice::Disk, shown.clone()), cx),
                false => drop_question(this, &owner, cx),
            },
        )
    }
}

/// The sign, what happened, and what the person is told of it, one line under the other.
fn words(palette: &Palette, lines: Vec<AnyElement>) -> Div {
    alert_words(palette, column().child(EDITOR_CONFLICT).children(lines)).items_start()
}

/// The row of the banner's buttons.
fn buttons() -> Div {
    row().justify_end().flex_wrap().gap(px(space::X8))
}

fn banner(palette: &Palette) -> Div {
    strip(palette)
        .flex_col()
        .items_stretch()
        .gap(px(space::X6))
        .debug_selector(|| "conflict-banner".to_owned())
}

#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod tests;
