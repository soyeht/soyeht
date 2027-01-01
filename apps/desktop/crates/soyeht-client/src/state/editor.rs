//! The part of the replica that is the editor's: what the engine said about files, and what the
//! person does in an editor pane. The rules are in `crate::editor`; this is where they meet the
//! panes, the focus and the problem line.

use super::{Effect, State};
use crate::{
    Command,
    editor::{EditorCommand, EditorEvent, EditorFile, Editors, close_rule},
    pane_close::{self, Closing},
};
use soyeht_protocol::{EventName, PaneMode, TextPosition};

impl State {
    pub(super) fn editor_event(&mut self, event: EditorEvent) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let EditorEvent::Opened(opened) = &event {
            if self.closed.contains(&opened.pane.pane_id) {
                return Vec::new();
            }
            // The file's pane may arrive before this answer, or after it.
            effects.extend(self.upsert_pane(opened.pane.clone()));
            effects.extend(self.focus_document(&opened.pane));
        }
        if matches!(&event, EditorEvent::Failed(_)) {
            self.clear_all_closing();
        }
        effects.extend(self.editors.apply(event, &self.panes));
        effects.extend(self.editors.settled_workspace_closes());
        self.note_closing(&effects);
        // What was said of typing during a wait is not left once the text is there.
        let waited = [EditorFile::CHOOSING, EditorFile::REREADING];
        if self.problem().is_some_and(|said| waited.contains(&said)) && !self.editors.is_choosing()
        {
            self.dismiss_problem();
        }
        effects
    }

    /// Closes a workspace and its panes, once what was typed in its documents has reached the
    /// engine, as `close_pane_effects` does for one pane. `losing` are the panes its question
    /// named.
    pub fn close_workspace_effects(
        &mut self,
        workspace_id: &str,
        losing: &[String],
    ) -> Vec<Effect> {
        if self.is_closing(workspace_id) {
            return Vec::new();
        }
        let effects = self.editors.close_workspace(workspace_id, losing);
        self.note_closing(&effects);
        effects
    }

    /// The panes of a workspace whose edits its close would lose, for its question to name.
    pub fn panes_asked_about(&self, workspace_id: &str) -> Vec<String> {
        self.editors.asked_about(workspace_id)
    }

    /// What closing the workspace asks, naming the files of `losing`; `None` for a workspace the
    /// engine no longer lists.
    pub fn workspace_close_question(
        &self,
        workspace_id: &str,
        losing: &[String],
    ) -> Option<Closing> {
        let workspace = self.workspace(workspace_id)?;
        let question = pane_close::workspace_confirmation(
            &workspace.name,
            self.panes_of(workspace_id).count(),
        );
        let names = losing
            .iter()
            .filter_map(|pane_id| self.editors.file_of_pane(pane_id))
            .filter(|file| file.is_settling())
            .map(|file| file.name())
            .collect();
        Some(match question {
            Closing::Confirm {
                title,
                message,
                confirm_title,
            } => Closing::Confirm {
                title,
                message: close_rule::workspace_message(names, &message),
                confirm_title,
            },
            Closing::Immediately => Closing::Immediately,
        })
    }

    /// The question before a press of close, when the file of the pane asks for one, and whether
    /// its yes loses what was typed. An editor tab in conflict with the disk asks too, which
    /// loses nothing.
    pub fn file_close_question(&self, pane_id: &str) -> Option<(Closing, bool)> {
        let file = self.editors.file_of_pane(pane_id)?;
        if file.close_asks() {
            let (title, message) = close_rule::question(&file.name());
            return Some((Closing::asking(title, message), true));
        }
        let tab = self.pane(pane_id)?.mode == PaneMode::Editor;
        (tab && file.doc.conflicted).then(|| {
            let (title, message) = close_rule::conflict_question(&file.name());
            (Closing::asking(title, message), false)
        })
    }

    /// Closes the pane whose edits the person answered are lost.
    pub fn close_losing_effects(&mut self, pane_id: &str) -> Vec<Effect> {
        if self.is_closing(pane_id) {
            return Vec::new();
        }
        let effects = if self.is_writing(pane_id) {
            self.editors
                .file_of_pane_mut(pane_id)
                .map(EditorFile::close_losing)
                .unwrap_or_default()
        } else {
            self.leave_tab(pane_id, true)
        };
        self.note_closing(&effects);
        effects
    }

    pub(super) fn editor_notification(
        &mut self,
        name: &EventName,
        params: serde_json::Value,
    ) -> serde_json::Result<Vec<Effect>> {
        self.editors.notification(name, params, &self.panes)
    }

    pub(super) fn handles_editor_event(name: &EventName) -> bool {
        Editors::handles(name)
    }

    /// Asks again for the first page of an editor or writing pane that could not get one.
    pub fn editor_retry(&mut self, pane_id: &str) -> Vec<Effect> {
        match self
            .pane(pane_id)
            .filter(|pane| matches!(pane.mode, PaneMode::Editor | PaneMode::Writing))
            .cloned()
        {
            Some(pane) => self.editors.retry(&pane),
            None => Vec::new(),
        }
    }

    /// Opens a file of the workspace in a tab: a preview that the next file replaces, or a
    /// permanent tab. While the engine lacks text typed in the preview tab, the new tab is
    /// permanent: the engine closes a preview it has no draft of for the next one, with what was
    /// typed.
    pub fn editor_open(&mut self, workspace_id: &str, path: &str, preview: bool) -> Vec<Effect> {
        self.pending.document_open = Some(self.pending.moves);
        let preview = preview && !self.editors.lacks_text_of_preview(workspace_id);
        vec![Effect::Send(Command::Editor(EditorCommand::Open {
            workspace_id: workspace_id.to_owned(),
            path: path.to_owned(),
            preview,
            at: None,
        }))]
    }

    /// Opens a file of the workspace in a permanent tab with the caret at `at`, as a click on
    /// `path:line` does: the file is shown from that line and the caret waits there.
    pub fn editor_open_at(
        &mut self,
        workspace_id: &str,
        path: &str,
        at: TextPosition,
    ) -> Vec<Effect> {
        self.pending.document_open = Some(self.pending.moves);
        self.editors.jump_after_open(workspace_id, path, at.clone());
        vec![Effect::Send(Command::Editor(EditorCommand::Open {
            workspace_id: workspace_id.to_owned(),
            path: path.to_owned(),
            preview: false,
            at: Some(at),
        }))]
    }

    /// Goes to the next (or previous) tab of the workspace the focused pane is in.
    pub fn editor_cycle(&mut self, workspace_id: &str, forward: bool) {
        let selected = self.focused_pane().map(|pane| pane.pane_id.clone());
        if let Some(next) =
            self.editors
                .cycled(workspace_id, selected.as_deref(), &self.panes, forward)
        {
            self.focus_pane(&next);
        }
    }

    /// The editor place of a workspace, which the "Editor" entry of the new-pane menu goes to:
    /// the tab that shows takes the keyboard. A workspace with no tab has nothing to focus and
    /// the place is its empty one, the project panel to pick a file from.
    pub fn editor_place(&self, workspace_id: &str) -> Vec<Effect> {
        let selected = self.focused_pane().map(|pane| pane.pane_id.clone());
        self.editors
            .active_pane(workspace_id, selected.as_deref(), &self.panes)
            .map(Effect::FocusPane)
            .into_iter()
            .collect()
    }

    /// Closes a pane, as the close button of its header asks. An editor pane is a tab, which
    /// closes after its edits have reached the engine, and so does a writing pane; any other pane
    /// closes at once. When the engine refuses an edit of a writing pane the close still goes on:
    /// the replica drops the edits and reads the engine's text again, and the failure is on the
    /// problem line.
    pub fn close_pane_effects(&mut self, pane_id: &str) -> Vec<Effect> {
        if self.is_closing(pane_id) {
            return Vec::new();
        }
        let effects = if self
            .pane(pane_id)
            .is_some_and(|pane| pane.mode == PaneMode::Editor)
        {
            self.editor_close_tab(pane_id)
        } else if self.is_writing(pane_id) {
            self.writing_close(pane_id)
        } else {
            vec![Effect::Send(Command::ClosePane {
                pane_id: pane_id.to_owned(),
            })]
        };
        self.note_closing(&effects);
        effects
    }

    /// Closes a tab. The edits that have not reached the engine go first, and the tab that was
    /// active before it takes over.
    pub fn editor_close_tab(&mut self, pane_id: &str) -> Vec<Effect> {
        self.leave_tab(pane_id, false)
    }

    fn leave_tab(&mut self, pane_id: &str, losing: bool) -> Vec<Effect> {
        let Some(pane) = self
            .pane(pane_id)
            .filter(|pane| pane.mode == PaneMode::Editor)
            .cloned()
        else {
            return Vec::new();
        };
        let selected = self.focused_pane().map(|pane| pane.pane_id.clone());
        let (mut effects, next) =
            self.editors
                .close_tab(&pane, selected.as_deref(), &self.panes, losing);
        effects.extend(next.map(Effect::FocusPane));
        effects
    }

    /// Pastes text into an editor pane; a text the engine would refuse is said on the problem
    /// line.
    pub fn editor_paste(&mut self, pane_id: &str, text: &str) -> Vec<Effect> {
        match self.editors.paste(pane_id, text) {
            Ok(effects) => effects,
            Err(reason) => {
                self.report(super::problem::kind::EDITOR_PASTE_REFUSED, reason);
                Vec::new()
            }
        }
    }
}
