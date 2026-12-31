//! Keys, the clipboard and the wheel, for the pane in front.

use super::{Modal, Paste, Workbench, quit};
use crate::{
    agent_keys::{pane_ring, plain_key, scroll_transcript, step_focus},
    composer_field::{chord_with_text, edit_of},
    destination::Destination,
    uninstall_ui,
    views::focus_conflict_choices,
};
use gpui::{App, Context, FocusHandle, Focusable, KeyDownEvent, Keystroke, Window};
use soyeht_client::{
    editor::keys::types_text,
    keys::{self, Modifiers},
    screen::TerminalScreen,
    terminal_input::Typed,
    text_input::keys::Edit,
};
use soyeht_protocol::PaneMode;

impl Workbench {
    /// The focused pane, when the place shown is its own.
    pub(crate) fn focused_pane_shown(&self) -> Option<&soyeht_protocol::Pane> {
        let pane = self.state.focused_pane()?;
        self.destination.shows(&pane.mode).then_some(pane)
    }

    /// Whether something covers the stage: a modal sheet, a popup menu or the start form.
    pub(crate) fn stage_covered(&self) -> bool {
        self.sheet_is_modal() || self.menus.any_open() || self.start_shown()
    }

    /// The focused pane when it is on the stage with no sheet, menu or start form over it.
    pub(crate) fn stage_focused_pane(&self) -> Option<&soyeht_protocol::Pane> {
        self.focused_pane_shown().filter(|_| !self.stage_covered())
    }

    pub(crate) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        // A sheet has the keyboard: nothing is pasted into a pane under it. The field of the
        // pairing sheet takes its own paste before this action is reached, so this is the paste of
        // a key or a menu item with no field in front.
        let Some(pane) = self.stage_focused_pane() else {
            return;
        };
        let (mode, pane_id) = (pane.mode.clone(), pane.pane_id.clone());
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if mode == PaneMode::Agent {
            self.paste_into_composer(&pane_id, &item, cx);
            return;
        }
        match self.keys_target(window, cx) {
            Some(KeyTarget::Editor(pane_id)) => {
                if let Some(text) = item.text() {
                    self.editor_paste(&pane_id, &text, cx);
                }
            }
            Some(KeyTarget::Terminal(pane_id)) => self.paste_terminal(&pane_id, cx),
            None => {}
        }
    }

    /// Gives the key to the open menu, and says whether it took it: Escape closes it, and the
    /// others move in it while no field holds the keyboard.
    fn menu_key(&mut self, key: &Keystroke, window: &Window, cx: &mut Context<Self>) -> bool {
        (key.key == "escape" && self.escape_menu(cx))
            || ((self.prefs.mode_menu.is_some()
                || window.focused(cx).is_none_or(|h| h == self.focus))
                && crate::views::menus::key(self, key, cx))
    }

    pub(crate) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        if quit::takes_key(self, &keystroke.key, cx) {
            return;
        }
        if let Some(modal) = self.front_modal() {
            match modal {
                Modal::Quit | Modal::AddMachine => {}
                Modal::Menu => {
                    if self.menu_key(keystroke, window, cx) {
                        cx.stop_propagation();
                    }
                }
                Modal::AvatarSettings => {
                    if crate::avatar_settings_ui::closes_sheet(&keystroke.key) {
                        crate::avatar_settings_ui::escape(self, cx);
                        cx.stop_propagation();
                    }
                }
                // Left to propagate, never stopped: a stopped key never reaches the text input of
                // the field that the pairing code is typed in.
                Modal::Pairing => {
                    if crate::pairing_ui::closes_sheet(&keystroke.key) {
                        crate::pairing_ui::close(self, cx);
                        cx.stop_propagation();
                    }
                }
                Modal::Uninstall | Modal::Trust => {
                    self.question_sheet_key(modal, event, window, cx);
                }
                Modal::Move => {
                    if crate::move_ui::closes(self, &keystroke.key) {
                        crate::move_ui::act(self, crate::move_ui::Act::Close, cx);
                    }
                    cx.stop_propagation();
                }
                Modal::FolderPicker => {
                    crate::folder_flow::key(self, keystroke, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }
        if crate::shortcuts::PREFERENCES.matches(keystroke) {
            if !self.prefs_open() {
                self.toggle_menu(crate::open_menu::Menu::Settings, cx);
            }
            cx.stop_propagation();
            return;
        }
        // F6 goes to the choices of a conflict. A terminal gets every Escape; others leave the zoom.
        let escape = keystroke.key == "escape";
        let plain = plain_key(event);
        if self.menu_key(keystroke, window, cx)
            || plain.is_some_and(|key| self.prefs_key(key, keystroke.modifiers.shift, window, cx))
            || (escape && self.escape_start(cx))
            || (plain == Some("tab") && self.tab_start_form(keystroke.modifiers.shift, window, cx))
            || focus_conflict_choices(self, event, window, cx)
            || (escape && self.escape_ends_zoom(window, cx))
        {
            cx.stop_propagation();
            return;
        }
        // A name being edited takes the keys its field does not handle: they are not the pane's.
        if self.rename.is_some() {
            return;
        }
        // The pane in front takes the keys only while the stage shows it and no field holds the
        // keyboard (`keys_target`, the rule the typed text follows too).
        let target = self.keys_target(window, cx);
        // An editor takes its keys, the platform key among them: on the Mac that is its shortcut key.
        if let Some(KeyTarget::Editor(pane_id)) = &target {
            if self.editor_key(pane_id, event, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // A copy with an agent pane in front takes what is selected in its transcript, when the
        // composer had no selection of its own; in a terminal the key is the program's.
        if let Some(pane_id) = self
            .stage_focused_pane()
            .filter(|pane| pane.mode == PaneMode::Agent)
            .map(|pane| pane.pane_id.clone())
        {
            if self.handle_agent_key(&pane_id, event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if edit_of(keystroke) == Some(Edit::Copy) && self.copy_transcript(cx) {
                cx.stop_propagation();
            }
            return;
        }
        // The platform key belongs to application shortcuts, never to the terminal.
        if keystroke.modifiers.platform {
            return;
        }
        if let Some(KeyTarget::Terminal(pane_id)) = target {
            self.terminal_key(&pane_id, event, cx);
        } else if self.rail_reachable() && plain == Some("tab") {
            step_tab(None, keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    /// Handles keyboard navigation inside Preferences: Tab and Shift+Tab move through the section
    /// rows and page controls; Up and Down move among the section rows when one has focus.
    fn prefs_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.prefs_open() {
            return false;
        }
        if self.prefs.mode_menu.is_some() {
            return true;
        }
        match key {
            "tab" => {
                let scope = self.prefs.sheet_focus(cx);
                step_tab(Some(&scope), shift, window, cx);
                true
            }
            "up" | "down" if !shift && self.prefs.section_has_focus(window) => {
                let handles = self.prefs.section_handles(cx);
                step_ring(&handles, key == "up", window, cx)
            }
            _ => false,
        }
    }

    /// Handles Tab, Shift+Tab, Escape (from a button), and PageUp/PageDown (in the composer) for
    /// the stage-focused agent pane. Returns whether the key was handled.
    fn handle_agent_key(
        &mut self,
        pane_id: &str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = plain_key(event) else {
            return false;
        };
        match key {
            "tab" => {
                let ring = pane_ring(self, pane_id, cx);
                ring.len() > 1
                    && ring.iter().any(|h| h.is_focused(window))
                    && step_ring(&ring, event.keystroke.modifiers.shift, window, cx)
            }
            "escape" => {
                let ring = pane_ring(self, pane_id, cx);
                if ring.iter().skip(1).any(|h| h.is_focused(window)) {
                    window.focus(&ring[0], cx);
                    cx.notify();
                    return true;
                }
                false
            }
            "pageup" | "pagedown" if !event.keystroke.modifiers.shift => {
                let field = self.composer_field(pane_id, cx);
                if !field.focus_handle(cx).is_focused(window) || field.read(cx).scrolls() {
                    return false;
                }
                scroll_transcript(self, pane_id, key == "pageup");
                cx.notify();
                true
            }
            _ => false,
        }
    }

    /// Encodes a non-text key press and sends it to the focused terminal pane.
    fn terminal_key(&mut self, pane_id: &str, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        // What a key types (a dead key, a letter, AltGr) comes through the platform's text input
        // (`text_input`), which composes it. The other keys are the program's.
        if types_text(&chord_with_text(keystroke), event.prefer_character_input) {
            return;
        }
        let application_cursor = self
            .state
            .screen(pane_id)
            .is_some_and(TerminalScreen::application_cursor);
        let modifiers = Modifiers {
            control: keystroke.modifiers.control,
            alt: keystroke.modifiers.alt,
            shift: keystroke.modifiers.shift,
        };
        if let Some(bytes) = keys::encode(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            modifiers,
            application_cursor,
        ) {
            self.send_input(pane_id, bytes, cx);
            cx.stop_propagation();
        }
    }

    /// Handles a key while the uninstall or trust question sheet is in front: Escape closes it,
    /// Tab/Left/Right walk its buttons, and every other key is swallowed.
    fn question_sheet_key(
        &mut self,
        modal: Modal,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((buttons, _)) = self.question_sheet_focus(cx) else {
            return;
        };
        if trust_sheet_key(&event.keystroke.key) == SheetKey::Defer {
            if modal == Modal::Uninstall {
                uninstall_ui::act(self, crate::views::UninstallAct::Cancel, cx);
            } else {
                self.defer_trust_prompt(cx);
            }
        } else if let Some(key) = plain_key(event)
            && matches!(key, "tab" | "left" | "right")
        {
            let back = key == "left" || (key == "tab" && event.keystroke.modifiers.shift);
            step_ring(&buttons, back, window, cx);
        }
        cx.stop_propagation();
    }

    /// Handles Tab and Shift+Tab inside the "Start with an agent" form.
    fn tab_start_form(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.start_shown() || self.menus.any_open() {
            return false;
        }
        let ring = self.start_ring(cx);
        let on_form = ring.len() > 1
            && window
                .focused(cx)
                .is_none_or(|held| held == self.focus || ring.contains(&held));
        on_form && step_ring(&ring, back, window, cx)
    }

    /// Whether the form that starts an agent is open in this place.
    pub(crate) fn start_shown(&self) -> bool {
        self.start.as_ref().is_some_and(|start| start.shown)
    }

    /// The pane that takes the keys, the paste and the typed text: the editor or the terminal in
    /// front. It takes them only while the stage shows it: a sheet or a place in front of it, or
    /// a form that has not yet taken the keyboard, keep them, as does a field that holds the
    /// keyboard (the title of a new task, a search line). What is typed there never reaches the
    /// pane behind.
    pub(crate) fn keys_target(&self, window: &Window, cx: &App) -> Option<KeyTarget> {
        let start_shown = self.start_shown();
        let free = panes_take_keys(
            (self.destination, start_shown),
            self.field_request.is_some(),
            pane_takes_keys(window.focused(cx), self.focus.clone()),
        ) && !self.sheet_is_modal()
            && !self.menus.any_open();
        let pane = self.focused_pane_shown()?;
        match pane.mode {
            PaneMode::Editor if free => Some(KeyTarget::Editor(pane.pane_id.clone())),
            PaneMode::Terminal if free && self.state.screen(&pane.pane_id).is_some() => {
                Some(KeyTarget::Terminal(pane.pane_id.clone()))
            }
            _ => None,
        }
    }

    /// The pane whose text has the keyboard: the editor in front, or the document whose field
    /// holds it.
    pub(crate) fn text_with_keyboard(&self, window: &Window, cx: &App) -> Option<String> {
        if let Some(KeyTarget::Editor(pane_id)) = self.keys_target(window, cx) {
            return Some(pane_id);
        }
        let pane_id = &self.focused_pane_shown()?.pane_id;
        let field = self.panes.get(pane_id)?.writing.field.as_ref()?;
        field
            .focus_handle(cx)
            .is_focused(window)
            .then(|| pane_id.clone())
    }

    /// Typing returns the view to the live bottom, as in every terminal.
    pub(crate) fn send_input(&mut self, pane_id: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
        match self.state.type_into_terminal(pane_id, bytes) {
            Typed::Refused => cx.notify(),
            Typed::Send { command, redraw } => {
                if redraw {
                    cx.notify();
                }
                self.send(command);
            }
        }
    }
}

/// Moves keyboard focus to the next or previous tab stop, staying inside `scope` when given.
fn step_tab(
    scope: Option<&FocusHandle>,
    back: bool,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let start = window.focused(cx);
    for _ in 0..256 {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        if scope.is_none_or(|scope| scope.contains_focused(window, cx))
            || window.focused(cx) == start
        {
            break;
        }
    }
    cx.notify();
}

/// Steps keyboard focus through `ring` and notifies the view.
fn step_ring(
    ring: &[FocusHandle],
    back: bool,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> bool {
    let refs: Vec<&FocusHandle> = ring.iter().collect();
    step_focus(&refs, back, window, cx);
    cx.notify();
    true
}

/// Whether the keyboard is with the pane in front rather than with a field of a form: nothing
/// holds it, or the window's own handle does.
fn pane_takes_keys<H: PartialEq>(focused: Option<H>, window: H) -> bool {
    focused.is_none_or(|focused| focused == window)
}

/// The pane that takes the keys (`keys_target`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyTarget {
    Terminal(String),
    Editor(String),
}

/// What a key does while the "Trust this folder?" sheet is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetKey {
    /// Closes the sheet like its close button.
    Defer,
    /// Reaches nothing: no pane under the sheet takes it. Enter does not pick an answer, as in
    /// the other sheets of the window.
    Swallow,
}

/// What the key named `key` does while the trust sheet is shown.
fn trust_sheet_key(key: &str) -> SheetKey {
    if key == "escape" {
        SheetKey::Defer
    } else {
        SheetKey::Swallow
    }
}

/// Whether the panes take the keys now: the stage shows them (`destination`, whether the start
/// form is shown), no form field has been asked for the keyboard and none holds it.
fn panes_take_keys(
    (destination, start_shown): (Destination, bool),
    field_requested: bool,
    keyboard_with_window: bool,
) -> bool {
    stage_shows_panes(destination, start_shown) && !field_requested && keyboard_with_window
}

/// Whether the stage draws the panes: no place of documents or tasks and no start form is in
/// front of them.
fn stage_shows_panes(destination: Destination, start_shown: bool) -> bool {
    destination.is_pane_grid() && !start_shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places that draw no panes.
    const NO_PANES: [Destination; 4] = [
        Destination::Tasks,
        Destination::Texts,
        Destination::Presentations,
        Destination::Screenplays,
    ];

    #[test]
    fn the_trust_sheet_takes_escape_to_close_and_swallows_every_other_key() {
        assert_eq!(trust_sheet_key("escape"), SheetKey::Defer);
        for key in ["enter", "a", "tab", "space", "up", "backspace", "c"] {
            assert_eq!(trust_sheet_key(key), SheetKey::Swallow, "{key}");
        }
    }

    #[test]
    fn the_panes_take_keys_only_while_the_stage_shows_them() {
        assert!(stage_shows_panes(Destination::Agents, false));
        assert!(stage_shows_panes(Destination::Terminal, false));
        assert!(!stage_shows_panes(Destination::Agents, true));
        for place in NO_PANES {
            assert!(!stage_shows_panes(place, false), "{place:?}");
        }
    }

    #[test]
    fn no_pane_takes_the_keys_behind_a_place_a_form_or_a_field() {
        // The Tasks place with nothing focused: what is typed is no pane's.
        assert!(!panes_take_keys((Destination::Tasks, false), false, true));
        // The frame before a form's field takes the keyboard.
        assert!(!panes_take_keys((Destination::Agents, false), true, true));
        // The start form in front of the panes.
        assert!(!panes_take_keys((Destination::Agents, true), false, true));
        // A field that holds the keyboard.
        assert!(!panes_take_keys((Destination::Agents, false), false, false));
        assert!(panes_take_keys((Destination::Editor, false), false, true));
        assert!(panes_take_keys((Destination::Terminal, false), false, true));
    }

    #[test]
    fn the_terminal_takes_the_keys_when_the_window_holds_the_keyboard() {
        assert!(pane_takes_keys(Some("window"), "window"));
        assert!(pane_takes_keys(None, "window"));
    }

    #[test]
    fn a_form_field_that_holds_the_keyboard_keeps_its_keys_from_the_terminal() {
        assert!(!pane_takes_keys(Some("title"), "window"));
    }

    /// A drawn window with the agent pane `t` in front and `copied` on the clipboard.
    fn agent_in_front<'a>(
        cx: &'a mut gpui::TestAppContext,
        copied: &str,
    ) -> (gpui::Entity<Workbench>, &'a mut gpui::VisualTestContext) {
        use crate::workbench::machines::testing;

        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.to_owned()));
        let workbench = testing::agent_window(cx);
        workbench.update(cx, |this, _| this.state.focus_pane("t"));
        let window = testing::draw(cx, &workbench);
        (workbench, window)
    }

    fn composer_text(this: &Workbench, cx: &App) -> String {
        this.panes
            .get("t")
            .and_then(|ui| ui.field.as_ref())
            .map(|field| field.read(cx).draft().text().to_owned())
            .unwrap_or_default()
    }

    #[gpui::test]
    fn pasting_behind_another_place_or_the_start_form_leaves_a_hidden_agent_alone(
        cx: &mut gpui::TestAppContext,
    ) {
        let (workbench, window) = agent_in_front(cx, "secret");
        workbench.update_in(window, |this, window, cx| {
            for place in NO_PANES.into_iter().chain([Destination::Editor]) {
                this.select_destination(place, cx);
                this.paste(&Paste, window, cx);
                assert_eq!(composer_text(this, cx), "", "{place:?}");
            }
            this.select_destination(Destination::Agents, cx);
            this.open_start(cx);
            assert!(this.start_shown());
            this.paste(&Paste, window, cx);
            assert_eq!(composer_text(this, cx), "", "start form");

            this.hide_start();
            this.paste(&Paste, window, cx);
            assert_eq!(composer_text(this, cx), "secret");
        });
    }

    #[gpui::test]
    fn a_paste_goes_to_the_field_that_has_the_keyboard(cx: &mut gpui::TestAppContext) {
        use crate::rename::RenameTarget;

        let (workbench, window) = agent_in_front(cx, "pasted");
        workbench.update_in(window, |this, window, cx| {
            this.begin_rename(RenameTarget::Pane("t".into()), "name", window, cx);
        });
        window.run_until_parked();
        window.dispatch_action(Paste);
        workbench.update_in(window, |this, _, cx| {
            let renamed = this
                .rename
                .as_ref()
                .map(|open| open.field.read(cx).draft().text());
            assert_eq!(renamed, Some("namepasted"));
            assert_eq!(composer_text(this, cx), "");
            this.cancel_rename(cx);
        });

        workbench.update_in(window, |this, window, cx| this.focus_input("t", window, cx));
        window.run_until_parked();
        window.dispatch_action(Paste);
        workbench.read_with(window, |this, cx| {
            assert_eq!(composer_text(this, cx), "pasted", "once");
        });
    }

    #[gpui::test]
    fn preferences_and_open_menus_keep_keys_and_paste_from_the_pane_behind(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::{open_menu::Menu, workbench::machines::testing};

        cx.write_to_clipboard(gpui::ClipboardItem::new_string("secret".into()));
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            let editor = testing::snapshot("editor");
            testing::tell(this, vec![soyeht_client::Event::Connected(editor)], cx);
            this.state.focus_pane("t");
        });
        let window = testing::draw(cx, &workbench);
        workbench.update_in(window, |this, window, cx| {
            window.focus(&this.focus, cx);
            assert_eq!(
                this.keys_target(window, cx),
                Some(KeyTarget::Editor("t".into()))
            );
            assert!(this.pane_keys_enabled());

            this.toggle_menu(Menu::Settings, cx);
            assert!(this.sheet_is_modal() && !this.pane_keys_enabled());
            assert_eq!(this.keys_target(window, cx), None);
            let before = this.sent.len();
            this.paste(&Paste, window, cx);
            assert_eq!(this.sent.len(), before);

            this.toggle_menu(Menu::NewPane, cx);
            assert!(!this.sheet_is_modal() && !this.pane_keys_enabled());
            assert_eq!(this.keys_target(window, cx), None);
            this.paste(&Paste, window, cx);
            assert_eq!(this.sent.len(), before);
        });
    }

    #[gpui::test]
    fn pasting_into_an_editor_ignores_paste_while_another_control_holds_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workbench::machines::testing::{self, typed};
        use serde_json::json;
        use soyeht_client::Event;

        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            let mut snap = testing::snapshot("editor");
            let file = json!({
                "fileId": "f", "paneId": "t", "workspaceId": "w", "path": "b.rs",
                "language": "rust", "revision": "1", "diskRevision": "1",
                "lineCount": 1, "byteCount": "2",
                "dirty": false, "conflicted": false, "watching": true
            });
            snap.files = vec![typed(file.clone())];
            testing::tell(
                this,
                vec![Event::Connected(snap), testing::page_of_ab(file)],
                cx,
            );
            this.state.focus_pane("t");
        });
        let window = testing::draw(cx, &workbench);
        workbench.update_in(window, |this, window, cx| {
            let other = cx.focus_handle();
            window.focus(&other, cx);
            assert_eq!(this.keys_target(window, cx), None);
            this.paste(&Paste, window, cx);
            assert!(this.state.editors.unsent().is_empty());

            window.focus(&this.focus, cx);
            this.paste(&Paste, window, cx);
            assert_eq!(this.state.editors.unsent().len(), 1);
        });
    }

    #[gpui::test]
    fn the_find_bar_pastes_a_line_and_deletes_whole_characters(cx: &mut gpui::TestAppContext) {
        use soyeht_client::editor::keys::Action;

        let workbench = crate::workbench::machines::testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            this.open_find("t");
            this.editor_paste("t", "\n  \nneedle\nsecond", cx);
            assert_eq!(this.panes.of("t").editor.find.query, "needle");
            for (query, left) in [("ae\u{0301}", "a"), ("x\u{1f44d}\u{1f3fd}", "x")] {
                this.panes.of("t").editor.find.query = query.into();
                this.find_key("t", Action::Backspace, false, cx);
                assert_eq!(this.panes.of("t").editor.find.query, left);
            }
        });
    }

    #[gpui::test]
    fn copy_ignores_a_hidden_or_covered_pane(cx: &mut gpui::TestAppContext) {
        use crate::{open_menu::Menu, workbench::CopySelection, workbench::machines::testing};

        let out = soyeht_client::streams::StreamOutput::Bytes {
            pane_id: "t".into(),
            bytes: b"hidden".to_vec(),
        };
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            this.apply(vec![soyeht_client::Event::Terminal(out)], cx);
            this.state.focus_pane("t");
        });
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("keep".into()));
        let window = testing::draw(cx, &workbench);
        let copied = |this: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>| {
            this.copy_selection(&CopySelection, window, cx);
            cx.read_from_clipboard().and_then(|item| item.text())
        };
        workbench.update_in(window, |this, window, cx| {
            let screen = this.state.screen_mut("t").unwrap();
            screen.begin_selection(0, 0, 1);
            screen.extend_selection(0, 5);
            this.select_destination(Destination::Tasks, cx);
            assert_eq!(copied(this, window, cx).as_deref(), Some("keep"));
            this.select_destination(Destination::Agents, cx);
            this.open_start(cx);
            assert_eq!(copied(this, window, cx).as_deref(), Some("keep"));
            this.hide_start();
            this.toggle_menu(Menu::NewPane, cx);
            assert_eq!(copied(this, window, cx).as_deref(), Some("keep"));
            this.close_menu(cx);
            assert_eq!(copied(this, window, cx).as_deref(), Some("hidden"));
        });
    }
}
