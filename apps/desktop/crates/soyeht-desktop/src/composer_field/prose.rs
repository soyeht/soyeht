//! What makes a composer field a field of prose, a text pane's text: Return adds a line, the
//! text is drawn in the looks its Markdown gives, the keys of the formats and of saving are the
//! pane's, the caret is a line, and the pane around the field scrolls to it.

use super::{ComposerField, chord_of, held::HeldInput};
use crate::{
    shortcuts,
    theme::{Palette, desktop},
};
use gpui::{
    Bounds, Context, EventEmitter, HighlightStyle, Keystroke, Pixels, ScrollHandle, Window, point,
    px, size,
};
use soyeht_client::{
    editor::keys::{Action, action},
    writing::{rules::format_shortcut, screenplay::LineStyle},
};
use soyeht_protocol::WritingFormatKind;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

/// The parts of a text that have a look, each as a range of its bytes with how it is drawn.
pub type Looks = Vec<(Range<usize>, HighlightStyle)>;

/// What a field that holds prose tells the pane that owns it, besides the keys it takes itself.
#[derive(Debug, Clone, PartialEq)]
pub enum ProseEvent {
    /// The text or the selection changed.
    Edited,
    /// A key that formats the selected text was pressed.
    Format(WritingFormatKind),
    /// The key that saves was pressed.
    Save,
    /// Undo (or redo, when `redo`) was asked of the document.
    Replay { redo: bool },
    /// Return (or Tab, when `tab`) was pressed in the page of a screenplay: it moves on to the
    /// next element.
    Advance { tab: bool },
    /// A key that edits was pressed while the text takes no edit.
    Refused,
    /// Return or Escape was pressed while the text takes no edit: the answer that keeps it.
    Keep,
    /// The keys that give up what the engine refused were pressed while the text takes no edit.
    Discard,
    /// A file from this computer was pasted into a remote document (contract 22, section 7).
    FileRefused,
}

impl EventEmitter<ProseEvent> for ComposerField {}

/// What a key does while the text takes no edit, for those that do something else then. Return,
/// Tab and Shift+Tab leave the keyboard in the text.
fn locked_key(keystroke: &Keystroke) -> Option<ProseEvent> {
    if action(&chord_of(keystroke)) == Some(Action::DiscardRefused) {
        return Some(ProseEvent::Discard);
    }
    let modifiers = &keystroke.modifiers;
    if modifiers.alt || modifiers.control || modifiers.platform {
        return None;
    }
    match keystroke.key.as_str() {
        "enter" | "escape" => Some(ProseEvent::Keep),
        "tab" => Some(ProseEvent::Refused),
        _ => None,
    }
}

/// Return or Tab on its own in the page of a screenplay.
fn advance_key(keystroke: &Keystroke) -> Option<ProseEvent> {
    let modifiers = &keystroke.modifiers;
    if modifiers.alt || modifiers.shift || modifiers.control || modifiers.platform {
        return None;
    }
    match keystroke.key.as_str() {
        "enter" => Some(ProseEvent::Advance { tab: false }),
        "tab" => Some(ProseEvent::Advance { tab: true }),
        _ => None,
    }
}

/// The parts of a field that holds prose (a writing pane's text) rather than a message: Return
/// adds a line, the text is drawn in the looks its Markdown gives, and the pane around it
/// scrolls to the caret.
pub(super) struct Prose {
    /// The parts of a text that have a look.
    looks: fn(&str, &Palette) -> Looks,
    /// The looks of the text last drawn, with what they were made for.
    drawn: Option<(u64, Looks)>,
    /// The text is the page of a screenplay: the style of each of its lines.
    page: Option<Vec<LineStyle>>,
    /// The document lives on another machine, so local file paths must not be pasted into it.
    remote: bool,
    /// Input queued while an undo or redo is on its way to the engine.
    pub(super) held: super::held::Held,
}

/// Where the scroll around a field moves to show the caret.
pub(super) struct Reveal {
    scroll: ScrollHandle,
    /// The caret, in the window, and the height of its line.
    at: gpui::Point<Pixels>,
    line: Pixels,
}

impl Reveal {
    /// Scrolls the least that brings the caret's line into the view, with a line of room when it
    /// fits.
    pub(super) fn apply(self, window: &mut Window) {
        let view = self.scroll.bounds();
        let margin = self
            .line
            .min(((view.size.height - self.line) * 0.5).max(px(0.0)));
        let (top, bottom) = (view.top() + margin, view.bottom() - margin);
        let shift = if self.at.y < top {
            top - self.at.y
        } else if self.at.y + self.line > bottom {
            bottom - (self.at.y + self.line)
        } else {
            return;
        };
        let offset = self.scroll.offset();
        let min_y = -self.scroll.max_offset().y;
        let next = (offset.y + shift).clamp(min_y, px(0.0));
        if next == offset.y {
            return;
        }
        self.scroll.set_offset(point(offset.x, next));
        window.refresh();
    }
}

impl ComposerField {
    /// The scroll handle that follows the caret of this field, created on first use.
    pub(crate) fn scroll_handle(&mut self) -> ScrollHandle {
        self.scroll.get_or_insert_with(ScrollHandle::new).clone()
    }

    /// A field for prose: `looks` says which parts of a text have a look, and `scroll` is the
    /// scroll of the pane around the field.
    pub fn prose(
        palette: &'static Palette,
        looks: fn(&str, &Palette) -> Looks,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            scroll: Some(scroll),
            prose: Some(Prose {
                looks,
                drawn: None,
                page: None,
                remote: false,
                held: Default::default(),
            }),
            ..Self::new(palette, cx)
        }
    }

    /// Marks this prose field as editing a document on another machine.
    pub fn set_remote(&mut self, remote: bool) {
        if let Some(prose) = &mut self.prose {
            prose.remote = remote;
        }
    }

    /// Refuses files from this computer pasted into a remote document (contract 22, section 7).
    pub(super) fn refuse_pasted_files(
        &self,
        item: &gpui::ClipboardItem,
        cx: &mut Context<Self>,
    ) -> bool {
        let has_files = item
            .entries()
            .iter()
            .any(|entry| matches!(entry, gpui::ClipboardEntry::ExternalPaths(_)));
        if has_files && self.prose.as_ref().is_some_and(|prose| prose.remote) {
            cx.emit(ProseEvent::FileRefused);
            return true;
        }
        false
    }

    /// A field for the page of a screenplay: prose with no Markdown looks, whose lines are drawn
    /// as `set_page` says.
    pub fn screenplay(
        palette: &'static Palette,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = Self::prose(palette, |_, _| Vec::new(), scroll, cx);
        if let Some(prose) = &mut field.prose {
            prose.page = Some(Vec::new());
        }
        field
    }

    /// The style of each line of the page, for the next frame.
    pub fn set_page(&mut self, styles: Vec<LineStyle>) {
        if let Some(prose) = &mut self.prose {
            prose.page = Some(styles);
        }
    }

    /// The style of each line when the text is a screenplay's page.
    pub(super) fn page_styles(&self) -> Option<&[LineStyle]> {
        self.prose.as_ref()?.page.as_deref()
    }

    /// Locked, the text of a field of prose is read, selected and copied, and not edited.
    pub fn set_locked(&mut self, locked: bool) {
        self.draft.set_locked(locked);
        if locked {
            self.drop_held();
        }
    }

    /// Puts `text` in place of the bytes `range`, the caret after it.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.draft.place(range.start, false);
        self.draft.place(range.end, true);
        self.draft.insert(text);
        self.goal_x = None;
        self.edited(true, cx);
        cx.notify();
    }

    /// Puts the caret at byte `at`, and scrolls the pane to it.
    pub fn place_caret(&mut self, at: usize, cx: &mut Context<Self>) {
        self.draft.place(at, false);
        self.goal_x = None;
        self.edited(true, cx);
        cx.notify();
    }

    /// Puts the text the engine has in place of what the field holds, without an edit of the
    /// person's. When `caret` is given, places the caret there and scrolls it into view.
    pub fn load(&mut self, text: &str, caret: Option<usize>, cx: &mut Context<Self>) {
        self.draft.load(text);
        if let Some(at) = caret {
            self.draft.place(at, false);
            self.reveal = true;
        }
        self.layout = None;
        self.goal_x = None;
        cx.notify();
    }

    /// The offset of the text under a window position.
    pub(super) fn offset_at(&self, position: gpui::Point<Pixels>) -> usize {
        let at = self
            .layout
            .as_ref()
            .map_or(self.draft.text().len(), |layout| {
                let (Ok(at) | Err(at)) = layout.index_for_position(position);
                at
            });
        at.min(self.draft.text().len())
    }

    /// Emits undo or redo for a prose field instead of playing its local history.
    pub(super) fn prose_replay(&mut self, redo: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(if self.draft.is_locked() {
            ProseEvent::Refused
        } else {
            ProseEvent::Replay { redo }
        });
        cx.notify();
    }

    /// Leaves the selection and puts the caret where it ended.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        let end = self.draft.selection().end;
        self.draft.place(end, false);
        self.edited(false, cx);
        cx.notify();
    }

    /// The selection as the bytes it started and ended at.
    pub fn selection_ends(&self) -> (usize, usize) {
        let selected = self.draft.selection();
        let head = self.draft.caret();
        let anchor = if head == selected.start {
            selected.end
        } else {
            selected.start
        };
        (anchor, head)
    }

    /// Tells a scrolling field to reveal the caret, and a prose field's owner that the text or
    /// selection changed.
    pub(super) fn edited(&mut self, reveal: bool, cx: &mut Context<Self>) {
        if self.scroll.is_some() {
            self.reveal |= reveal;
        }
        if self.prose.is_some() {
            cx.emit(if self.draft.take_refused() {
                ProseEvent::Refused
            } else {
                ProseEvent::Edited
            });
        }
    }

    /// The keys of prose that are not edits: the formats of the selected text, and saving.
    /// True when the key was one of them.
    pub(super) fn prose_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.draft.is_locked()
            && let Some(asked) = locked_key(keystroke)
        {
            cx.emit(asked);
            cx.stop_propagation();
            return true;
        }
        let modifiers = &keystroke.modifiers;
        let command = shortcuts::command_held(modifiers);
        let plain = !modifiers.alt && !modifiers.shift;
        let save = || {
            (plain && action(&chord_of(keystroke)) == Some(Action::Save))
                .then_some(ProseEvent::Save)
        };
        let asked = if self.page_styles().is_some() {
            // The formats are Markdown's: the page of a screenplay has none.
            advance_key(keystroke).or_else(save)
        } else if plain {
            format_shortcut(&keystroke.key, command)
                .map(ProseEvent::Format)
                .or_else(save)
        } else {
            None
        };
        let Some(asked) = asked else {
            return false;
        };
        if self.is_holding() {
            self.push_held(HeldInput::Prose(asked));
        } else {
            cx.emit(asked);
        }
        cx.stop_propagation();
        true
    }

    /// The parts of the text that have a look, made again only when the text or the palette
    /// changed.
    pub(super) fn looks(&mut self) -> Looks {
        let Some(prose) = &mut self.prose else {
            return Vec::new();
        };
        let mut hasher = DefaultHasher::new();
        self.draft.text().hash(&mut hasher);
        std::ptr::from_ref(self.palette).hash(&mut hasher);
        let key = hasher.finish();
        if prose.drawn.as_ref().is_none_or(|(known, _)| *known != key) {
            prose.drawn = Some((key, (prose.looks)(self.draft.text(), self.palette)));
        }
        prose
            .drawn
            .as_ref()
            .map(|(_, looks)| looks.clone())
            .unwrap_or_default()
    }

    /// The caret of a field of prose while it has the keyboard: a line as tall as the text's, at
    /// the caret. A message line draws its caret as a block over the character instead, which
    /// cannot show at the end of a line.
    pub(super) fn thin_caret(
        &self,
        bounds: Bounds<Pixels>,
        focused: bool,
    ) -> Option<(Bounds<Pixels>, u32)> {
        if self.prose.is_none()
            || !focused
            || self.draft.has_selection()
            || self.draft.is_composing()
        {
            return None;
        }
        let (origin, height) = match &self.layout {
            Some(layout) => (
                layout.position_for_index(self.draft.caret())?,
                layout.line_height(),
            ),
            None => (bounds.origin, bounds.size.height),
        };
        let width = px(desktop::EDITOR_CARET_WIDTH);
        Some((Bounds::new(origin, size(width, height)), self.palette.ink))
    }

    /// What the paint of a scrolling field does when the caret moved: show it.
    pub(super) fn take_reveal(&mut self) -> Option<Reveal> {
        let scroll = self.scroll.as_ref()?;
        if !std::mem::take(&mut self.reveal) {
            return None;
        }
        let layout = self.layout.as_ref()?;
        Some(Reveal {
            scroll: scroll.clone(),
            at: layout.position_for_index(self.draft.caret())?,
            line: layout.line_height(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::held::tests::key;
    use super::*;

    fn pressed(keys: &str) -> Option<ProseEvent> {
        advance_key(&Keystroke::parse(keys).unwrap())
    }

    #[test]
    fn return_and_tab_on_their_own_move_a_screenplay_on() {
        assert_eq!(pressed("enter"), Some(ProseEvent::Advance { tab: false }));
        assert_eq!(pressed("tab"), Some(ProseEvent::Advance { tab: true }));
    }

    #[test]
    fn a_modified_key_or_another_key_does_not() {
        for keys in ["shift-enter", "shift-tab", "ctrl-enter", "alt-tab", "a"] {
            assert_eq!(pressed(keys), None, "{keys}");
        }
    }

    #[gpui::test]
    fn pasting_files_attaches_only_when_allowed_and_refuses_remote_prose(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::composer_field::{ComposerEvent, new_field};
        use gpui::{AppContext, ClipboardEntry, ClipboardItem, ExternalPaths};
        use std::{cell::Cell, path::PathBuf, rc::Rc};

        let palette = crate::theme::ThemeName::DEFAULT.palette();
        let file = ClipboardEntry::ExternalPaths(ExternalPaths(
            [PathBuf::from("/local/note.txt")].into_iter().collect(),
        ));
        let text = ClipboardItem::new_string("note.txt".into())
            .entries
            .pop()
            .unwrap();
        let item = ClipboardItem {
            entries: vec![file, text],
        };

        let plain = cx.update(|cx| new_field(palette, cx));
        let (attached, refused) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        let (a_flag, r_flag) = (Rc::clone(&attached), Rc::clone(&refused));
        let remote = cx.new(|cx| {
            let mut field =
                ComposerField::prose(palette, |_, _| Vec::new(), ScrollHandle::new(), cx);
            field.set_remote(true);
            field
        });
        cx.update(|cx| {
            cx.subscribe(&plain, move |_, e: &ComposerEvent, _| {
                if *e == ComposerEvent::Attach {
                    a_flag.set(true);
                }
            })
            .detach();
            cx.subscribe(&remote, move |_, e: &ProseEvent, _| {
                if *e == ProseEvent::FileRefused {
                    r_flag.set(true);
                }
            })
            .detach();
            cx.write_to_clipboard(item);
        });
        plain.update(cx, |field, cx| field.paste(cx));
        cx.read(|cx| assert_eq!(plain.read(cx).draft().text(), "note.txt"));
        assert!(!attached.get());

        plain.update(cx, |field, cx| {
            field.clear(cx);
            field.allow_attachments();
            field.paste(cx);
        });
        assert!(attached.get() && cx.read(|cx| plain.read(cx).draft().text().is_empty()));

        remote.update(cx, |field, cx| field.paste(cx));
        assert!(refused.get() && cx.read(|cx| remote.read(cx).draft().text().is_empty()));
    }

    #[gpui::test]
    fn cutting_in_a_secret_field_keeps_the_text_and_clipboard(cx: &mut gpui::TestAppContext) {
        let palette = crate::theme::ThemeName::DEFAULT.palette();
        let field = cx.update(|cx| crate::composer_field::new_secret_field(palette, cx));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("keep".into()));
        field.update(cx, |field, cx| {
            field.insert("token", cx);
            field.draft.select_all();
            field.cut(cx);
        });
        cx.read(|cx| {
            assert_eq!(field.read(cx).draft().text(), "token");
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("keep")
            );
        });
    }

    #[gpui::test]
    fn a_secret_field_holds_no_newline(cx: &mut gpui::TestAppContext) {
        use crate::composer_field::{new_field, new_form_field, new_secret_field};
        use gpui::ClipboardItem;

        let palette = crate::theme::ThemeName::DEFAULT.palette();
        let (form, secret, message) = cx.update(|cx| {
            (
                new_form_field(palette, cx),
                new_secret_field(palette, cx),
                new_field(palette, cx),
            )
        });
        let shift_enter = key("shift-enter");
        {
            let window = cx.add_empty_window();
            for field in [&form, &secret, &message] {
                window.update(|window, cx| {
                    field.update(cx, |field, cx| field.key_down(&shift_enter, window, cx));
                });
            }
        }
        cx.read(|cx| {
            assert_eq!(form.read(cx).draft().text(), "\n");
            assert_eq!(secret.read(cx).draft().text(), "");
            assert_eq!(message.read(cx).draft().text(), "\n");
        });
        cx.write_to_clipboard(ClipboardItem::new_string("\nhello\r\nworld\n".into()));
        for (field, expected) in [
            (&form, "\nhello\nworld\n"),
            (&secret, "helloworld"),
            (&message, "\nhello\nworld\n"),
        ] {
            field.update(cx, |field, cx| {
                field.clear(cx);
                field.paste(cx);
            });
            cx.read(|cx| assert_eq!(field.read(cx).draft().text(), expected));
        }
    }

    #[gpui::test]
    fn dragging_a_selection_in_a_scrolling_field_requests_reveal(cx: &mut gpui::TestAppContext) {
        use gpui::{AppContext, MouseButton, MouseMoveEvent};

        let palette = crate::theme::ThemeName::DEFAULT.palette();
        let field =
            cx.new(|cx| ComposerField::prose(palette, |_, _| Vec::new(), ScrollHandle::new(), cx));
        field.update(cx, |field, cx| {
            field.insert("one\ntwo\nthree", cx);
            field.reveal = false;
            field.dragging = true;
            field.drag_to(
                &MouseMoveEvent {
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                cx,
            );
        });
        cx.read(|cx| {
            assert!(field.read(cx).reveal);
        });
    }

    #[gpui::test]
    fn pasting_many_lines_scrolls_composer_keeping_send_and_caret_in_view(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::{theme::composer, workbench::machines::testing};
        use gpui::ClipboardItem;

        let workbench = testing::agent_window(cx);
        let field = workbench.update(cx, |this, cx| {
            let pane_id = this.state.panes()[0].pane_id.clone();
            this.composer_field(&pane_id, cx)
        });
        let handle = cx.update(|cx| {
            cx.windows().into_iter().next().unwrap_or_else(|| {
                cx.open_window(gpui::WindowOptions::default(), |_, _| workbench.clone())
                    .unwrap()
                    .into()
            })
        });
        let mut visual = gpui::VisualTestContext::from_window(handle, cx);
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };

        // Short text keeps its single-line height with no scrolling.
        field.update(&mut visual, |field, cx| field.insert("hello", cx));
        draw(&mut visual);
        let short_height = visual.read(|cx| {
            let field = field.read(cx);
            let scroll = field.scroll.as_ref().unwrap();
            let bounds = field.bounds.unwrap();
            assert_eq!(scroll.max_offset().y, px(0.0));
            assert!((scroll.bounds().size.height - bounds.size.height).abs() <= px(1.0));
            scroll.bounds().size.height
        });

        // Pasting 200 lines caps the composer, keeps Send in the window, and reveals the caret.
        let many = (1..=200)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        visual.write_to_clipboard(ClipboardItem::new_string(many));
        field.update(&mut visual, |field, cx| {
            field.clear(cx);
            field.paste(cx);
            field.edited(true, cx);
            cx.notify();
        });
        draw(&mut visual);
        draw(&mut visual);

        let window_height = workbench.read_with(&visual, |this, _| this.window.height);
        visual.read(|cx| {
            let field = field.read(cx);
            let scroll = field.scroll.as_ref().unwrap();
            let view = scroll.bounds();
            let layout = field.layout.as_ref().unwrap();
            let line = layout.line_height();
            let caret = layout.position_for_index(field.draft.caret()).unwrap();
            assert!(view.size.height > short_height);
            assert!(view.size.height <= line * 6.0 + line);
            assert!(scroll.offset().y < px(0.0));
            let send_bottom = view.bottom() + px(composer::ROW_SPACING + composer::CONTROL_HEIGHT);
            assert!(
                send_bottom <= px(window_height),
                "{send_bottom:?} > {window_height}"
            );
            assert!(caret.y >= view.top() && caret.y + line <= view.bottom() + px(1.0));
        });
    }

    #[gpui::test]
    fn prose_emits_replay_ignores_undo_while_composing_and_other_fields_keep_local_history(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::composer_field::new_field;
        use gpui::AppContext;
        use std::{cell::RefCell, rc::Rc};

        let palette = crate::theme::ThemeName::DEFAULT.palette();
        let prose =
            cx.new(|cx| ComposerField::prose(palette, |_, _| Vec::new(), ScrollHandle::new(), cx));
        let plain = cx.update(|cx| new_field(palette, cx));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&seen);
        cx.update(|cx| {
            cx.subscribe(&prose, move |_, event: &ProseEvent, _| {
                if matches!(event, ProseEvent::Replay { .. }) {
                    record.borrow_mut().push(event.clone());
                }
            })
            .detach();
        });
        for field in [&prose, &plain] {
            field.update(cx, |field, cx| field.insert("ab", cx));
        }
        let undo_key = if shortcuts::ON_MAC { "cmd-z" } else { "ctrl-z" };
        let redo_key = if shortcuts::ON_MAC {
            "cmd-shift-z"
        } else {
            "ctrl-y"
        };
        {
            let window = cx.add_empty_window();
            window.update(|window, cx| {
                prose.update(cx, |f, cx| {
                    f.key_down(&key(undo_key), window, cx);
                    f.key_down(&key(redo_key), window, cx);
                    f.draft.replace_and_mark(None, "n", None);
                    f.key_down(&key(undo_key), window, cx);
                });
                plain.update(cx, |f, cx| f.key_down(&key(undo_key), window, cx));
                assert_eq!(plain.read(cx).draft().text(), "");
                plain.update(cx, |f, cx| f.key_down(&key(redo_key), window, cx));
            });
        }
        assert_eq!(
            *seen.borrow(),
            vec![
                ProseEvent::Replay { redo: false },
                ProseEvent::Replay { redo: true },
            ]
        );
        cx.read(|cx| {
            assert_eq!(prose.read(cx).draft().text(), "abn");
            assert_eq!(plain.read(cx).draft().text(), "ab");
        });
    }
}
