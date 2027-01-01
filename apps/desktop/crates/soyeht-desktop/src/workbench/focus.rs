//! Which pane has the keyboard, and moving it.

use super::{
    Workbench,
    input::KeyTarget,
    pane_keys::{Move, keeps_arrows_for_text},
};
use crate::{composer_field::ComposerField, destination::Destination};
use gpui::{Context, Entity, FocusHandle, Focusable, Window};
use soyeht_client::{
    Command, State,
    layout::focus::{pane_after, pane_toward},
};
use soyeht_protocol::{PaneMode, WorkspacePaneLayoutAxis as Axis};

/// The modal sheet or popup menu currently in front, in the z-order `views/mod.rs` draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modal {
    Quit,
    Menu,
    AvatarSettings,
    AddMachine,
    Pairing,
    Uninstall,
    Move,
    Trust,
    FolderPicker,
}

impl Workbench {
    pub(crate) fn focus_pane(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.focus_pane(pane_id);
        self.preedit = None;
        self.announce_focus();
        self.close_menu(cx);
        self.focus_request = None;
        self.field_request = None;
        self.stage.reveal = Some(pane_id.to_owned());
        self.focus_input(pane_id, window, cx);
        cx.notify();
    }

    // The pane keys (`pane_keys`): split, move the focus, open and close a pane.

    fn focused_pane_id(&self) -> Option<String> {
        self.state.focused_pane().map(|pane| pane.pane_id.clone())
    }

    /// Whether the pane keys act: the agents' place, which shows every pane, with nothing over it
    /// and no name being edited. Elsewhere a key that closed or split a pane would act on one that
    /// is not on screen, or steal a key from the field.
    pub(crate) fn pane_keys_enabled(&self) -> bool {
        !self.stage_covered() && self.rename.is_none() && self.arrangement_editable()
    }

    /// Whether "New Pane" acts: wherever the "+" button of the top bar does, with no modal sheet
    /// over the window.
    pub(crate) fn new_pane_enabled(&self) -> bool {
        self.state.connection == soyeht_client::Connection::Connected && !self.sheet_is_modal()
    }

    /// Whether the workspace-switch keys act: more than one workspace, nothing over the stage, no
    /// form open and no name being edited.
    pub(crate) fn workspace_keys_enabled(&self) -> bool {
        let covered = self.stage_covered() || self.form_open() || self.rename.is_some();
        !covered && self.state.workspaces().len() > 1
    }

    /// Selects `workspace_id` as a click on its tab does, and focuses its active pane if shown.
    pub(crate) fn choose_workspace(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_workspace(workspace_id, cx);
        if let Some(pane_id) = self.focused_pane_shown().map(|pane| pane.pane_id.clone()) {
            self.focus_input(&pane_id, window, cx);
        } else {
            self.focus_pane_or_window(cx);
        }
    }

    pub(super) fn step_workspace(
        &mut self,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_keys_enabled() {
            return;
        }
        let workspaces = self.state.workspaces();
        let len = workspaces.len();
        let current = self
            .state
            .selected_workspace_id()
            .and_then(|id| workspaces.iter().position(|w| w.workspace_id == id))
            .unwrap_or(0);
        let next = (current as isize + by).rem_euclid(len as isize) as usize;
        let target = workspaces[next].workspace_id.clone();
        self.choose_workspace(&target, window, cx);
    }

    /// Whether the rail's buttons take the Tab key: no pane, sheet, menu, form or rename holds
    /// the keyboard.
    pub(crate) fn rail_reachable(&self) -> bool {
        !self.stage_covered()
            && !self.form_open()
            && self.rename.is_none()
            && self.focused_pane_shown().is_none()
    }

    /// Runs `act` on the focused pane, when the pane keys act.
    fn on_focused_pane(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &str, &mut Context<Self>),
    ) {
        if !self.pane_keys_enabled() {
            return;
        }
        if let Some(pane_id) = self.focused_pane_id() {
            act(self, &pane_id, cx);
        }
    }

    pub(super) fn split_focused(&mut self, axis: Axis, cx: &mut Context<Self>) {
        self.on_focused_pane(cx, |this, pane_id, cx| {
            if !this.state.split_pending(pane_id) {
                this.split_pane(pane_id, axis, cx);
            }
        });
    }

    /// The zoom key: the focused pane alone on the stage, or all of them again (ADR 0184).
    pub(super) fn zoom_focused(&mut self, cx: &mut Context<Self>) {
        self.on_focused_pane(cx, |this, pane_id, cx| {
            this.stage.zoom.toggle(Some(pane_id));
            this.stage.zoom_workspace = this
                .state
                .selected_workspace()
                .map(|workspace| workspace.workspace_id.clone());
            this.stage.reveal = Some(pane_id.to_owned());
            cx.notify();
        });
    }

    /// Escape ends the zoom unless the keyboard needs it: a terminal, an editor, a document, a
    /// page, or a field that holds the keyboard (the composer takes its own Escape and ends the
    /// zoom when it has nothing to dismiss, `dismiss_composer`). Returns whether it did.
    pub(super) fn escape_ends_zoom(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let focused = self.focused_pane_id();
        let owned = self.keys_target(window, cx).is_some()
            || focused.as_deref().is_some_and(|pane_id| {
                self.is_document(pane_id)
                    || self
                        .state
                        .pane(pane_id)
                        .is_some_and(|pane| pane.mode == PaneMode::Web)
            })
            || window
                .focused(cx)
                .is_some_and(|handle| handle != self.focus);
        let ended = self.stage.zoom.escape(owned);
        if ended {
            cx.notify();
        }
        ended
    }

    pub(super) fn move_focus(&mut self, step: Move, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pane_keys_enabled() {
            cx.propagate();
            return;
        }
        let Some(from) = self.focused_pane_id() else {
            return;
        };
        // A text that is edited keeps the arrows: they move its selection.
        let editing_text = matches!(self.keys_target(window, cx), Some(KeyTarget::Editor(_)));
        let composer_is_empty = self.panes.get(&from).and_then(|ui| {
            let field = ui.field.as_ref().or_else(|| {
                ui.writing
                    .field
                    .as_ref()
                    .or(ui.web.address.as_ref())
                    .filter(|field| field.focus_handle(cx).is_focused(window))
            })?;
            Some(field.read(cx).draft().text().is_empty())
        });
        if (editing_text && matches!(step, Move::Toward(_)))
            || keeps_arrows_for_text(step, composer_is_empty)
        {
            cx.propagate();
            return;
        }
        let Some((_, tree)) = self.arrangement() else {
            return;
        };
        let target = match step {
            Move::Toward(direction) => pane_toward(&tree, &from, direction),
            Move::By(by) => pane_after(&tree, Some(&from), by),
        };
        if let Some(target) = target.filter(|target| *target != from) {
            self.focus_pane(&target, window, cx);
        }
    }

    pub(super) fn open_new_pane_menu(&mut self, cx: &mut Context<Self>) {
        if self.new_pane_enabled() {
            self.toggle_menu(crate::open_menu::Menu::NewPane, cx);
        }
    }

    pub(super) fn close_focused(&mut self, cx: &mut Context<Self>) {
        self.on_focused_pane(cx, |this, pane_id, cx| this.request_close_pane(pane_id, cx));
    }

    /// Moves keyboard focus to where `pane_id` takes its input: the composer of an agent, the
    /// window for a terminal.
    pub(crate) fn focus_input(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.input_focus(pane_id, cx);
        window.focus(&handle, cx);
    }

    pub(crate) fn input_focus(&mut self, pane_id: &str, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(text) = self.writing_focus(pane_id, cx) {
            return text;
        }
        if self
            .state
            .pane(pane_id)
            .is_some_and(|pane| pane.mode == PaneMode::Web)
            && let Some(handle) = self.web_focus(pane_id, cx)
        {
            return handle;
        }
        let is_agent = self
            .state
            .pane(pane_id)
            .is_some_and(|pane| pane.mode == PaneMode::Agent);
        if !is_agent {
            return self.focus.clone();
        }
        self.composer_field(pane_id, cx).focus_handle(cx)
    }

    /// Called at the start of a frame: honours a request to move keyboard focus.
    pub(crate) fn apply_focus_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form_open = self.form_open();
        match grant(&mut self.field_request, &mut self.focus_request, form_open) {
            Some(Grant::Field(handle)) => window.focus(&handle, cx),
            Some(Grant::Pane(pane_id)) => self.focus_input(&pane_id, window, cx),
            None => {}
        }
    }

    pub(crate) fn uninstall_keys(&mut self, cx: &mut Context<Self>) -> crate::views::UninstallKeys {
        self.uninstall_keys
            .get_or_insert_with(|| crate::views::UninstallKeys::new(cx))
            .clone()
    }

    /// Which modal sheet or popup menu is in front, matching the draw order in `views/mod.rs`.
    pub(crate) fn front_modal(&self) -> Option<Modal> {
        if self.quit.asks() {
            Some(Modal::Quit)
        } else if self.menus.any_open() && !self.prefs_open() {
            Some(Modal::Menu)
        } else if crate::avatar_settings_ui::shown(self) {
            Some(Modal::AvatarSettings)
        } else if self.machines.adding().is_some() {
            Some(Modal::AddMachine)
        } else if self.state.pairing.shown() {
            Some(Modal::Pairing)
        } else if self.uninstall.shown() {
            Some(Modal::Uninstall)
        } else if self.moving.as_ref().is_some_and(|held| held.shown) {
            Some(Modal::Move)
        } else if self.state.trust_prompt().is_some() {
            Some(Modal::Trust)
        } else if self.folder_choice.is_some() {
            Some(Modal::FolderPicker)
        } else {
            None
        }
    }

    /// The enabled buttons and initial button of the frontmost uninstall or trust question sheet.
    pub(crate) fn question_sheet_focus(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(Vec<FocusHandle>, FocusHandle)> {
        match self.front_modal()? {
            Modal::Uninstall => {
                let keys = self.uninstall_keys(cx);
                Some((keys.buttons(&self.uninstall), keys.cancel))
            }
            Modal::Trust => {
                let workspace_id = self.state.trust_prompt()?.workspace_id.clone();
                let keys = self.trust_keys(&workspace_id, cx);
                Some((vec![keys.trust, keys.restrict.clone()], keys.restrict))
            }
            _ => None,
        }
    }

    fn focus_window_if_other(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.focused(cx).is_none_or(|held| held != self.focus) {
            window.focus(&self.focus, cx);
        }
    }

    fn restore_sheet_focus(
        &mut self,
        owned: Option<FocusHandle>,
        extra: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if window
            .focused(cx)
            .is_none_or(|held| held == self.focus || owned.as_ref() == Some(&held) || extra)
        {
            self.focus_pane_or_window(cx);
        }
    }

    /// Holds keyboard focus on the frontmost modal sheet that owns all keys, restores focus when
    /// it closes, and settles Start form focus off a button that is no longer drawn.
    pub(crate) fn hold_sheet_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_sheet_button = window.focused(cx).is_some_and(|held| {
            self.trust_keys
                .as_ref()
                .is_some_and(|keys| keys.owns(&held))
                || self
                    .uninstall_keys
                    .as_ref()
                    .is_some_and(|keys| keys.owns(&held))
        });
        if self.state.trust_prompt().is_none() {
            self.trust_keys = None;
        }
        if self.front_modal().is_some() || self.prefs_open() {
            self.cancel_rename(cx);
        }
        match self.front_modal() {
            Some(Modal::Quit | Modal::Move | Modal::FolderPicker) => {
                self.field_request = None;
                self.focus_window_if_other(window, cx);
                self.sheet_holds_keys = true;
            }
            Some(Modal::Uninstall | Modal::Trust) => {
                self.field_request = None;
                if let Some((buttons, default)) = self.question_sheet_focus(cx)
                    && window
                        .focused(cx)
                        .is_none_or(|held| !buttons.contains(&held))
                {
                    window.focus(&default, cx);
                }
                self.sheet_holds_keys = true;
            }
            Some(Modal::Menu) => {
                self.sheet_holds_keys = false;
                if on_sheet_button && self.field_request.is_none() {
                    if self
                        .menus
                        .current()
                        .is_some_and(super::menus::takes_window_focus)
                    {
                        window.focus(&self.focus, cx);
                    } else {
                        self.focus_pane_or_window(cx);
                    }
                }
            }
            Some(Modal::AvatarSettings) => {
                self.sheet_holds_keys = false;
                if on_sheet_button && self.field_request.is_none() {
                    window.focus(&self.focus, cx);
                }
            }
            Some(Modal::AddMachine | Modal::Pairing) => {
                let restore = std::mem::take(&mut self.sheet_holds_keys);
                let owned = self.menu_focus.take();
                if (restore || on_sheet_button) && self.field_request.is_none() {
                    self.restore_sheet_focus(owned, on_sheet_button, window, cx);
                }
            }
            None => {
                if std::mem::take(&mut self.sheet_holds_keys) {
                    let owned = self.menu_focus.take();
                    let extra = on_sheet_button || self.prefs.contains_focus(window, cx);
                    self.restore_sheet_focus(owned, extra, window, cx);
                }
                self.settle_start_keys(window, cx);
            }
        }
    }

    /// Moves focus off a Start form button that is no longer drawn.
    fn settle_start_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefs_open() {
            return;
        }
        let Some(held) = window.focused(cx) else {
            return;
        };
        let owned = self
            .start_keys
            .as_ref()
            .is_some_and(|keys| keys.owns(&held));
        if !owned || self.start_ring(cx).contains(&held) {
            return;
        }
        if let Some(start) = self.start.as_ref().filter(|start| start.shown) {
            window.focus(&start.field.focus_handle(cx), cx);
        } else {
            self.focus_pane_or_window(cx);
        }
    }

    /// Gives the keyboard back to what is on top on the next frame: the avatar's settings (the
    /// window), the open Add a machine sheet, the pairing sheet, Preferences, the Start form, the
    /// pane in front, or the window.
    pub(crate) fn focus_pane_or_window(&mut self, cx: &mut Context<Self>) {
        if crate::avatar_settings_ui::shown(self) {
            self.focus_request = None;
            self.field_request = Some(self.focus.clone());
            return;
        }
        if let Some(form) = self.machines.adding() {
            self.focus_request = None;
            self.field_request = Some(form.target.focus_handle(cx));
            return;
        }
        if self.state.pairing.shown() {
            self.focus_request = None;
            self.field_request = Some(crate::pairing_ui::sheet_focus(self, cx));
            return;
        }
        if self.prefs_open() {
            self.focus_request = None;
            self.focus_prefs_section(cx);
            return;
        }
        if let Some(start) = self.start.as_ref().filter(|start| start.shown) {
            self.focus_request = None;
            self.field_request = Some(start.field.focus_handle(cx));
            return;
        }
        match self.focused_pane_shown().map(|pane| pane.pane_id.clone()) {
            Some(pane_id) => {
                self.field_request = None;
                self.focus_request = Some(pane_id);
            }
            None => {
                self.focus_request = None;
                self.field_request = Some(self.focus.clone());
            }
        }
    }

    /// Asks that `field`, the first of a sheet or form that has just opened, take the keyboard on
    /// the next frame. Every form opens this way, so that its first field never waits for a click.
    pub(crate) fn focus_field_when_drawn(
        &mut self,
        field: &Entity<ComposerField>,
        cx: &mut Context<Self>,
    ) {
        self.field_request = Some(field.focus_handle(cx));
    }

    /// A sheet that is modal for the window's actions is shown: the trust question, the uninstall
    /// question, the pairing sheet, the avatar screen, the folder picker, the Add a machine sheet
    /// or the one of "Move to...". No action that changes a pane or a workspace runs under it,
    /// whichever way it arrives (its key, or the menu item, which no key handler sees); a copy may.
    pub(crate) fn sheet_is_modal(&self) -> bool {
        modal_sheet_shown(&self.state)
            || self.uninstall.shown()
            || self.window_sheet_open()
            || crate::move_ui::has_keys(self)
            || self.quit.asks()
            || self.prefs_open()
    }

    /// A sheet the window keeps itself is open: the folder picker or Add a machine.
    fn window_sheet_open(&self) -> bool {
        self.folder_choice.is_some() || self.machines.adding().is_some()
    }

    /// A sheet or form is on the stage and owns the keyboard: a sheet that is modal for actions
    /// (see [`Workbench::sheet_is_modal`]), the new-task sheet, the new-document form of the place
    /// on the stage, or the "Start with an agent" form. A pane that asks for the keyboard
    /// meanwhile (a terminal that finished opening, say) waits.
    pub(crate) fn form_open(&self) -> bool {
        self.sheet_is_modal()
            || self.start.as_ref().is_some_and(|start| start.shown)
            || (self.destination == Destination::Tasks && self.tasks_ui.form_shown())
            || self.places.form_open_in(self.destination)
    }

    pub(crate) fn announce_focus(&mut self) {
        if let Some(pane_id) = self.state.focused_pane().map(|pane| pane.pane_id.clone()) {
            self.send(Command::Focus { pane_id });
        }
    }
}

/// Whether a sheet that is modal for actions is shown (see [`Workbench::sheet_is_modal`]).
fn modal_sheet_shown(state: &State) -> bool {
    state.trust_prompt().is_some() || state.pairing.shown() || state.avatar_settings().is_some()
}

/// Who takes the keyboard at the start of a frame.
#[derive(Debug, PartialEq, Eq)]
enum Grant<F, P> {
    /// The first field of a form that just opened.
    Field(F),
    /// The pane that was asked for.
    Pane(P),
}

/// Settles the requests of a frame. The field of a form that just opened wins over a pane's
/// request of the same frame, which used to override it. While a form is open a pane's request
/// is kept, not granted: it takes the keyboard when the form closes.
fn grant<F, P>(
    field: &mut Option<F>,
    pane: &mut Option<P>,
    form_open: bool,
) -> Option<Grant<F, P>> {
    if let Some(field) = field.take() {
        return Some(Grant::Field(field));
    }
    if form_open {
        return None;
    }
    pane.take().map(Grant::Pane)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pairing_sheet_is_modal_for_actions_while_it_is_shown_and_not_after() {
        let mut state = State::default();
        assert!(!modal_sheet_shown(&state));
        state.open_pairing();
        assert!(modal_sheet_shown(&state), "a sheet waiting for its window");
        state.pairing.close();
        assert!(!modal_sheet_shown(&state));
    }

    #[test]
    fn a_form_that_just_opened_takes_the_keyboard_before_a_pane_of_the_same_frame() {
        let (mut field, mut pane) = (Some("title"), Some("terminal"));
        assert_eq!(
            grant(&mut field, &mut pane, true),
            Some(Grant::Field("title"))
        );
        assert_eq!(field, None);
        // The pane's request waits for the form to close.
        assert_eq!(pane, Some("terminal"));
    }

    #[test]
    fn a_pane_asking_while_a_form_is_open_does_not_take_the_keyboard() {
        let (mut field, mut pane): (Option<&str>, _) = (None, Some("terminal"));
        assert_eq!(grant(&mut field, &mut pane, true), None);
        assert_eq!(pane, Some("terminal"));
    }

    #[test]
    fn the_waiting_pane_takes_the_keyboard_once_the_form_is_gone() {
        let (mut field, mut pane): (Option<&str>, _) = (None, Some("terminal"));
        assert_eq!(
            grant(&mut field, &mut pane, false),
            Some(Grant::Pane("terminal"))
        );
        assert_eq!(pane, None);
    }

    #[test]
    fn with_nothing_asked_nothing_moves() {
        let (mut field, mut pane): (Option<&str>, Option<&str>) = (None, None);
        assert_eq!(grant(&mut field, &mut pane, false), None);
    }
}
