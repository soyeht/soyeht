//! Closing tabs and workspaces: what was typed in a document reaches the engine first, and where
//! it cannot, the pane stays and says why, or the person is asked (`EditorFile::close`, contract
//! 09, item 14a). Also what keeps the engine from dropping that text on its own.

use super::{EditorCommand, EditorFile, Editors, close_rule, close_rule::Ended, tabs};
use crate::{Command, Effect};
use soyeht_protocol::Pane;
use std::collections::BTreeMap;

impl Editors {
    /// Closes a tab, with `losing` after the person answered that its edits are lost, and names
    /// the tab that takes over when it was the one showing and closes at once. A tab that stays,
    /// for now or for good, keeps its place: one that closes later hands over then
    /// (`successor_of`).
    pub fn close_tab(
        &mut self,
        pane: &Pane,
        selected: Option<&str>,
        panes: &[Pane],
        losing: bool,
    ) -> (Vec<Effect>, Option<String>) {
        let ids = self.tab_ids(&pane.workspace_id, panes);
        let showing = self
            .active_pane(&pane.workspace_id, selected, panes)
            .as_deref()
            == Some(&pane.pane_id);
        let stays = self
            .file_of_pane(&pane.pane_id)
            .is_some_and(|file| !file.closes_at_once(losing));
        let next = (showing && !stays)
            .then(|| tabs::successor(&pane.pane_id, &ids, self.history_of(&pane.workspace_id)))
            .flatten();
        if let Some(history) = self.history.get_mut(&pane.workspace_id).filter(|_| !stays) {
            history.retain(|other| *other != pane.pane_id);
        }
        let effects = match self.file_of_pane_mut(&pane.pane_id) {
            Some(file) if losing => file.close_losing(),
            Some(file) => file.close(),
            None => vec![Effect::Send(Command::ClosePane {
                pane_id: pane.pane_id.clone(),
            })],
        };
        (effects, next)
    }

    /// The tab that takes over when `pane` closes: see `tabs::successor`.
    pub(crate) fn successor_of(&self, pane: &Pane, panes: &[Pane]) -> Option<String> {
        let ids = self.tab_ids(&pane.workspace_id, panes);
        tabs::successor(&pane.pane_id, &ids, self.history_of(&pane.workspace_id))
    }

    /// The panes of a workspace whose files the person is asked about before they are lost.
    pub(crate) fn asked_about(&self, workspace_id: &str) -> Vec<String> {
        self.files
            .values()
            .filter(|file| file.doc.workspace_id == workspace_id && file.close_asks())
            .map(|file| file.doc.pane_id.clone())
            .collect()
    }

    /// Closes the workspace now, or once the edits of its documents have reached the engine.
    /// `losing` are the panes the question named, whose edits are lost with it. A file that
    /// cannot send its edits holds the workspace open and is said; the others send theirs all the
    /// same, so that the next close finds what each of them needs.
    pub fn close_workspace(&mut self, workspace_id: &str, losing: &[String]) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut stays = Vec::new();
        for file in self
            .files
            .values_mut()
            .filter(|file| file.doc.workspace_id == workspace_id)
        {
            let (words, sent) = file.workspace_press(losing.contains(&file.doc.pane_id));
            effects.extend(sent);
            stays.extend(words.map(|words| (file.name(), words)));
        }
        if !stays.is_empty() {
            self.closing.remove(workspace_id);
            self.files
                .values_mut()
                .filter(|file| file.doc.workspace_id == workspace_id)
                .for_each(EditorFile::not_started);
            effects.extend(lines(stays));
        } else if self.is_settling(workspace_id) {
            self.closing.insert(workspace_id.to_owned());
        } else {
            effects.push(close(workspace_id));
        }
        effects
    }

    /// The workspaces that were waiting for their edits and have none left to wait for now.
    pub fn settled_workspace_closes(&mut self) -> Vec<Effect> {
        let ready: Vec<String> = self
            .closing
            .iter()
            .filter(|workspace_id| !self.is_settling(workspace_id))
            .cloned()
            .collect();
        ready
            .iter()
            .map(|workspace_id| {
                self.closing.remove(workspace_id);
                close(workspace_id)
            })
            .collect()
    }

    /// Stops the close that waits for the edits of a file, for `ended`, and says why.
    pub(super) fn stop_close(&mut self, file_id: &str, ended: Ended) -> Option<Effect> {
        let file = self.files.get_mut(file_id)?;
        let workspace = self.closing.contains(&file.doc.workspace_id);
        let words = file.stop_waiting(ended, workspace)?;
        let said = file.say(words);
        let workspace_id = file.doc.workspace_id.clone();
        self.call_off(&workspace_id);
        Some(said)
    }

    /// The close of a workspace that waited for edits is not made.
    fn call_off(&mut self, workspace_id: &str) {
        if self.closing.remove(workspace_id) {
            self.files
                .values_mut()
                .filter(|file| file.doc.workspace_id == workspace_id)
                .for_each(EditorFile::keep);
        }
    }

    /// Calls off a waiting workspace close and releases its remaining files from waiting on it.
    pub(super) fn cancel_workspace_close(&mut self, workspace_id: &str) {
        self.call_off(workspace_id);
        self.files
            .values_mut()
            .filter(|file| file.doc.workspace_id == workspace_id)
            .for_each(EditorFile::leave_workspace_close);
    }

    /// A person who typed while the close of the workspace waited has gone on: it is not made,
    /// whichever of its files they typed in.
    pub(crate) fn heed_typing(&mut self, pane_id: &str) {
        let typed_in = self
            .file_of_pane_mut(pane_id)
            .and_then(|file| file.take_typed().then(|| file.doc.workspace_id.clone()));
        let Some(workspace_id) = typed_in.filter(|id| self.closing.contains(id)) else {
            return;
        };
        self.cancel_workspace_close(&workspace_id);
    }

    /// A close or command that waits for edits a conflict now holds would wait for ever.
    pub(super) fn conflicted_closes(&mut self) -> Vec<Effect> {
        let held: Vec<String> = self
            .files
            .values()
            .filter(|file| file.has_unsent() && file.waits_for_choice())
            .map(|file| file.doc.file_id.clone())
            .collect();
        let mut effects = Vec::new();
        for file_id in held {
            let stopped = self.stop_close(&file_id, Ended::Conflict);
            // What is on its way may leave nothing for the conflict to hold.
            let held_up = self
                .files
                .get_mut(&file_id)
                .filter(|file| file.is_held_up());
            let gave_up = held_up.and_then(|file| {
                let gave_up = file.give_up_commands().then(|| file.not_done_line());
                effects.extend(file.choice_overtaken());
                gave_up
            });
            // A close that stops says more than a command that is not done.
            effects.extend(stopped.or(gave_up));
        }
        effects
    }

    /// The connection was lost: a place asked for will not be answered, what was typed waits,
    /// and a close that waited for it is not made on the next connection, where the person has
    /// not seen what became of the edits.
    pub fn connection_lost(&mut self) -> Vec<Effect> {
        let mut stopped = Vec::new();
        let mut given_up = Vec::new();
        for file in self.files.values_mut() {
            let workspace = self.closing.contains(&file.doc.workspace_id);
            let words = file.stop_waiting(Ended::Lost, workspace);
            stopped.extend(words.map(|words| (file.name(), words)));
            if file.disconnected() {
                given_up.push((
                    file.name(),
                    soyeht_protocol::client_policy::EDITOR_EDITS_HELD,
                ));
            }
        }
        self.jumps.clear();
        self.closing.clear();
        // A close that stops says more than a command that is not done.
        let said = if stopped.is_empty() {
            given_up
        } else {
            stopped
        };
        lines(said).into_iter().collect()
    }

    /// Before the first write of a file whose tab is not known to be permanent, the tab is
    /// pinned: a preview the engine has no draft of is closed for the next file previewed, from
    /// this window or another client's, and the text on its way would go with it.
    pub(super) fn pinned(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        let mut sent = Vec::with_capacity(effects.len());
        for effect in effects {
            if let Effect::Send(Command::Editor(EditorCommand::Write {
                file_id,
                writing: false,
                ..
            })) = &effect
                && let Some(file) = self.files.get(file_id)
                && !file.pin_asked
                && !self.known_permanent(file)
            {
                sent.push(Effect::Send(Command::Editor(EditorCommand::Pin {
                    workspace_id: file.doc.workspace_id.clone(),
                    path: file.doc.path.clone(),
                })));
                if let Some(file) = self.files.get_mut(file_id) {
                    file.pin_asked = true;
                }
            }
            sent.push(effect);
        }
        sent
    }

    /// Whether the engine lacks text typed in the workspace's preview tab. A tab that is not
    /// known to be permanent counts as the preview.
    pub(crate) fn lacks_text_of_preview(&self, workspace_id: &str) -> bool {
        self.files.values().any(|file| {
            file.doc.workspace_id == workspace_id
                && file.is_settling()
                && !self.known_permanent(file)
        })
    }

    fn known_permanent(&self, file: &EditorFile) -> bool {
        self.tabs
            .get(&file.doc.workspace_id)
            .into_iter()
            .flatten()
            .filter(|tab| tab.pane_id == file.doc.pane_id)
            .any(|tab| {
                !tab.preview || tab.preview_revision.as_deref() != Some(file.doc.revision.as_str())
            })
    }

    fn is_settling(&self, workspace_id: &str) -> bool {
        self.files
            .values()
            .any(|file| file.doc.workspace_id == workspace_id && file.holds_a_workspace_close())
    }
}

/// The line that says which text is gone with panes that closed, when one did.
pub(super) fn lost<'a>(files: impl Iterator<Item = &'a EditorFile>) -> Option<Effect> {
    let paths: Vec<String> = files
        .filter_map(EditorFile::lost_path)
        .map(str::to_owned)
        .collect();
    (!paths.is_empty()).then_some(Effect::Lost(paths))
}

/// One line about several files, those with the same words named together.
fn lines(said: Vec<(String, &str)>) -> Option<Effect> {
    let mut by_words: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (name, words) in said {
        by_words.entry(words).or_default().push(name);
    }
    let lines: Vec<String> = by_words
        .into_iter()
        .map(|(words, mut names)| {
            names.sort();
            close_rule::about(&names.join(", "), words)
        })
        .collect();
    (!lines.is_empty()).then(|| Effect::Say(lines.join(" ")))
}

fn close(workspace_id: &str) -> Effect {
    Effect::Send(Command::CloseWorkspace {
        workspace_id: workspace_id.to_owned(),
    })
}
