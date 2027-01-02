//! Renaming a workspace (its tab) or a pane (its header) where its name is drawn: the name
//! becomes a one-line field, Return keeps the new name, Escape drops it, and moving the keyboard
//! elsewhere keeps it, as in a file manager. The rules for a name are `soyeht_client::clean_name`.

use crate::composer_field::{ComposerEvent, ComposerField, new_field};
use crate::workbench::Workbench;
use gpui::{Context, Entity, Focusable, Window};
pub(crate) use soyeht_client::state::RenameTarget;
use soyeht_client::text_input::keys::Edit;

/// The name being edited.
pub(crate) struct Rename {
    pub(crate) target: RenameTarget,
    pub(crate) field: Entity<ComposerField>,
    /// The field has had the keyboard: losing it afterwards ends the rename.
    had_focus: bool,
}

impl Workbench {
    /// The field of the name being edited, when it is `target`'s.
    pub(crate) fn rename_field(&self, target: &RenameTarget) -> Option<Entity<ComposerField>> {
        self.rename
            .as_ref()
            .filter(|rename| &rename.target == target)
            .map(|rename| rename.field.clone())
    }

    /// Turns the name of `target` into a field holding `current`, with the keyboard. The whole name
    /// is selected, so what is typed takes its place.
    pub(crate) fn begin_rename(
        &mut self,
        target: RenameTarget,
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rename_field(&target).is_some() {
            return;
        }
        self.commit_rename(cx);
        self.close_menu(cx);
        let field = new_field(self.theme.palette(), cx);
        field.update(cx, |field, cx| {
            field.insert(current, cx);
            field.apply_edit(Edit::SelectAll, cx);
        });
        cx.subscribe(&field, |this, _, event: &ComposerEvent, cx| match event {
            ComposerEvent::Submit => this.commit_rename(cx),
            ComposerEvent::Dismiss => this.cancel_rename(cx),
            ComposerEvent::Attach => {}
        })
        .detach();
        // The first click of a double click asked to focus a pane on the next frame; on a slow
        // frame that would take the keyboard from the field the second click opens.
        self.focus_request = None;
        self.field_request = None;
        window.focus(&field.focus_handle(cx), cx);
        self.rename = Some(Rename {
            target,
            field,
            had_focus: false,
        });
        cx.notify();
    }

    fn rename_target_exists(&self, target: &RenameTarget) -> bool {
        match target {
            RenameTarget::Workspace(id) => self.state.workspace(id).is_some(),
            RenameTarget::Pane(id) => self.state.pane(id).is_some(),
        }
    }

    /// Sends the new name, when the target still exists and it differs from the name now.
    pub(crate) fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        if !self.rename_target_exists(&rename.target) {
            self.focus_pane_or_window(cx);
            cx.notify();
            return;
        }
        let typed = rename.field.read(cx).draft().text().to_owned();
        if let Some(command) = self.state.rename_request(&rename.target, &typed) {
            self.send(command);
        }
        cx.notify();
    }

    pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            cx.notify();
        }
    }

    /// Cancels an active rename when its workspace or pane closed elsewhere.
    pub(crate) fn cancel_gone_rename(&mut self, cx: &mut Context<Self>) {
        if self
            .rename
            .as_ref()
            .is_some_and(|rename| !self.rename_target_exists(&rename.target))
        {
            self.rename = None;
            self.focus_pane_or_window(cx);
            cx.notify();
        }
    }

    /// Called at the start of a frame: a rename whose field lost the keyboard is over.
    pub(crate) fn settle_rename(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.cancel_gone_rename(cx);
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        if rename.field.focus_handle(cx).is_focused(window) {
            rename.had_focus = true;
        } else if rename.had_focus {
            self.commit_rename(cx);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::workbench::machines::testing;
    use serde_json::json;
    use soyeht_client::{Command, Event};
    use soyeht_protocol::EventName;

    /// Another window closed the pane "t", or the workspace "w", as `name` says.
    pub(crate) fn closed_elsewhere(name: EventName) -> Vec<Event> {
        let params = json!({"eventId": "1", "at": "now", "paneId": "t", "workspaceId": "w"});
        vec![Event::Notification { name, params }]
    }

    #[gpui::test]
    fn closing_the_renamed_pane_or_workspace_cancels_rename_and_restores_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        let workbench = testing::agent_window(cx);
        let window = testing::draw(cx, &workbench);
        workbench.update_in(window, |this, window, cx| {
            this.begin_rename(RenameTarget::Pane("t".into()), "t", window, cx);
            let field = this.rename.as_ref().unwrap().field.clone();
            field.update(cx, |f, cx| f.replace("new-name", cx));
            testing::tell(this, closed_elsewhere(EventName::PaneClosed), cx);
            assert!(this.rename.is_none());
            assert_eq!(this.field_request, Some(this.focus.clone()));
            this.commit_rename(cx);
            assert!(
                !this
                    .sent
                    .iter()
                    .any(|c| matches!(c, Command::RenamePane { .. }))
            );

            this.begin_rename(RenameTarget::Workspace("w".into()), "w", window, cx);
            testing::tell(this, closed_elsewhere(EventName::WorkspaceClosed), cx);
            assert!(this.rename.is_none());
            assert_eq!(this.field_request, Some(this.focus.clone()));
        });
    }
}
