//! Input queued by a prose field while an undo or redo is on its way to the engine.

use super::{ComposerField, ProseEvent};
use gpui::Context;
use soyeht_client::text_input::keys::Edit;
use std::collections::VecDeque;

/// One input action held until the page of an undo or redo has landed.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum HeldInput {
    /// Committed text from the platform input handler.
    Text(String),
    /// An editing or caret-moving key command.
    Edit(Edit),
    /// A prose command (screenplay advance, format, save).
    Prose(ProseEvent),
}

/// Queue of prose inputs held while an undo or redo is in flight.
#[derive(Default)]
pub(super) struct Held {
    active: bool,
    queue: VecDeque<HeldInput>,
}

impl Held {
    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    pub(super) fn needs_release(&self) -> bool {
        self.active || !self.queue.is_empty()
    }

    pub(super) fn push(&mut self, input: HeldInput) {
        self.queue.push_back(input);
    }

    pub(super) fn pop(&mut self) -> Option<HeldInput> {
        self.queue.pop_front()
    }

    pub(super) fn clear(&mut self) {
        self.active = false;
        self.queue.clear();
    }
}

impl ComposerField {
    /// Whether this prose field is holding input while an undo or redo is on its way.
    pub(super) fn is_holding(&self) -> bool {
        self.prose
            .as_ref()
            .is_some_and(|prose| prose.held.is_active())
    }

    /// Tells a prose field whether an undo or redo is on its way to the engine.
    pub fn set_holding(&mut self, holding: bool) {
        if let Some(prose) = &mut self.prose {
            prose.held.set_active(holding);
        }
    }

    /// Whether this prose field is holding input or still has queued input to play.
    pub fn needs_release(&self) -> bool {
        self.prose
            .as_ref()
            .is_some_and(|prose| prose.held.needs_release())
    }

    /// Drops any held input and stops holding.
    pub fn drop_held(&mut self) {
        if let Some(prose) = &mut self.prose {
            prose.held.clear();
        }
    }

    pub(super) fn push_held(&mut self, input: HeldInput) {
        if let Some(prose) = &mut self.prose {
            prose.held.push(input);
        }
    }

    pub(super) fn hold_text(&mut self, text: &str) -> bool {
        if !self.is_holding() {
            return false;
        }
        if !text.is_empty() {
            self.push_held(HeldInput::Text(text.to_owned()));
        }
        true
    }

    pub(super) fn hold_edit(&mut self, edit: Edit) -> bool {
        if !self.is_holding() || edit == Edit::Copy {
            return false;
        }
        self.push_held(HeldInput::Edit(edit));
        true
    }

    /// Stops holding input and plays queued actions in order through the ordinary input paths,
    /// stopping at a queued undo, redo or prose command until it has landed.
    pub fn release_held(&mut self, cx: &mut Context<Self>) {
        if self.draft.is_locked() {
            self.drop_held();
            return;
        }
        self.set_holding(false);
        while let Some(input) = self.prose.as_mut().and_then(|prose| prose.held.pop()) {
            match input {
                HeldInput::Text(text) => {
                    self.draft.replace_in_range(None, &text);
                    self.typed(cx);
                }
                HeldInput::Edit(edit) => {
                    let replay = matches!(edit, Edit::Undo | Edit::Redo);
                    self.apply_edit(edit, cx);
                    if replay {
                        self.set_holding(true);
                        break;
                    }
                }
                HeldInput::Prose(event) => {
                    cx.emit(event);
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::shortcuts;
    use gpui::{
        AppContext, ClipboardItem, Entity, EntityInputHandler, KeyDownEvent, Keystroke,
        ScrollHandle, Window,
    };
    use std::{cell::RefCell, rc::Rc};

    pub(in crate::composer_field) fn key(keys: &str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(keys).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }

    fn load_and_release(
        cx: &mut gpui::TestAppContext,
        field: &Entity<ComposerField>,
        text: &str,
        caret: usize,
    ) {
        field.update(cx, |field, cx| {
            field.load(text, Some(caret), cx);
            field.release_held(cx);
        });
    }

    /// Runs `act` on the field in a window, which the keys and the input handler ask for.
    fn in_window(
        cx: &mut gpui::TestAppContext,
        field: &Entity<ComposerField>,
        act: impl FnOnce(&mut ComposerField, &mut Window, &mut Context<ComposerField>),
    ) {
        let window = cx.add_empty_window();
        window.update(|window, cx| field.update(cx, |field, cx| act(field, window, cx)));
    }

    /// The text of the field, which holds no input any more.
    fn text_at_rest(cx: &gpui::TestAppContext, field: &Entity<ComposerField>) -> String {
        field.read_with(cx, |field, _| {
            assert!(!field.needs_release());
            field.draft().text().to_owned()
        })
    }

    fn prose_field(cx: &mut gpui::TestAppContext) -> Entity<ComposerField> {
        let palette = crate::theme::ThemeName::DEFAULT.palette();
        cx.new(|cx| ComposerField::prose(palette, |_, _| Vec::new(), ScrollHandle::new(), cx))
    }

    #[gpui::test]
    fn held_input_queues_edits_paste_and_committed_text_without_marking_or_changing_screen(
        cx: &mut gpui::TestAppContext,
    ) {
        let field = prose_field(cx);
        field.update(cx, |field, cx| {
            field.load("one two three", Some(7), cx);
            field.set_holding(true);
        });
        cx.write_to_clipboard(ClipboardItem::new_string("pasted ".into()));
        let word_back = if shortcuts::ON_MAC {
            "alt-backspace"
        } else {
            "ctrl-backspace"
        };
        let paste_key = if shortcuts::ON_MAC { "cmd-v" } else { "ctrl-v" };
        in_window(cx, &field, |field, window, cx| {
            field.key_down(&key(word_back), window, cx);
            field.key_down(&key("delete"), window, cx);
            field.key_down(&key(paste_key), window, cx);
            // Marked composition text is not queued; only the committed text is.
            field.replace_and_mark_text_in_range(None, "n", None, window, cx);
            field.replace_text_in_range(None, "ñ", window, cx);
            assert_eq!(field.draft().text(), "one two three");
            assert!(!field.draft().is_composing());
        });
        load_and_release(cx, &field, "one two three", 7);
        cx.read(|cx| {
            assert_eq!(field.read(cx).draft().text(), "one pasted ñthree");
        });

        // Cut and Paste while holding reads the clipboard when played, not when held.
        cx.write_to_clipboard(ClipboardItem::new_string("stale".into()));
        let cut_key = if shortcuts::ON_MAC { "cmd-x" } else { "ctrl-x" };
        let all_key = if shortcuts::ON_MAC { "cmd-a" } else { "ctrl-a" };
        in_window(cx, &field, |field, window, cx| {
            field.set_holding(true);
            field.key_down(&key(all_key), window, cx);
            field.key_down(&key(cut_key), window, cx);
            field.key_down(&key(paste_key), window, cx);
        });
        load_and_release(cx, &field, "fresh", 5);
        cx.read(|cx| assert_eq!(field.read(cx).draft().text(), "fresh"));
    }

    #[gpui::test]
    fn release_held_stops_at_queued_undo_until_the_next_release(cx: &mut gpui::TestAppContext) {
        let field = prose_field(cx);
        let replays = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&replays);
        cx.update(|cx| {
            cx.subscribe(&field, move |_, event: &ProseEvent, _| {
                if let ProseEvent::Replay { redo } = event {
                    seen.borrow_mut().push(*redo);
                }
            })
            .detach();
        });
        let undo_key = if shortcuts::ON_MAC { "cmd-z" } else { "ctrl-z" };
        in_window(cx, &field, |field, window, cx| {
            field.load("hi", Some(2), cx);
            field.set_holding(true);
            field.replace_text_in_range(None, "a", window, cx);
            field.key_down(&key(undo_key), window, cx);
            field.replace_text_in_range(None, "b", window, cx);
        });
        field.update(cx, |field, cx| field.release_held(cx));
        cx.read(|cx| {
            assert_eq!(field.read(cx).draft().text(), "hia");
            assert!(field.read(cx).is_holding());
            assert!(field.read(cx).needs_release());
        });
        assert_eq!(*replays.borrow(), vec![false]);

        load_and_release(cx, &field, "hi", 2);
        assert_eq!(text_at_rest(cx, &field), "hib");

        // Locking the field drops held input instead of playing it.
        replays.borrow_mut().clear();
        in_window(cx, &field, |field, window, cx| {
            field.set_holding(true);
            field.replace_text_in_range(None, "c", window, cx);
            field.key_down(&key(undo_key), window, cx);
            field.set_locked(true);
            field.release_held(cx);
        });
        assert_eq!(text_at_rest(cx, &field), "hib");
        assert!(replays.borrow().is_empty());
    }
}
