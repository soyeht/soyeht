//! How a folder becomes a workspace, which folders are offered again, and which workspace is
//! selected when one closes. The Mac and iOS keep the same rules (`WorkspaceFolderPolicy`,
//! `WorkspaceNaming`, `WorkspaceTabStripPolicy`), and `contracts/vectors/workspaces.json` holds
//! the cases all of them pass.

use super::{Effect, State, problem};
use crate::{Command, new_agent::NewAgent};
use soyeht_protocol::Workspace;

/// Why a typed or chosen path cannot be a workspace's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPathProblem {
    Empty,
    NotAbsolute,
}

impl FolderPathProblem {
    /// What to tell the person.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::Empty => "Choose a folder.",
            Self::NotAbsolute => {
                "Use the full path from the top of the disk, such as /home/you/project."
            }
        }
    }
}

/// What opening a folder does: select the workspace that has it, or make one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderOpening {
    /// A workspace already has this folder.
    Existing(String),
    /// No workspace has it: the engine is asked to make one with this name and path.
    New { name: String, path: String },
}

/// A folder to offer again: where a workspace is rooted, or a folder a pane runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFolder {
    pub path: String,
    pub name: String,
    /// The workspace already rooted here, if any.
    pub workspace_id: Option<String>,
}

/// What starting an agent asks for: the workspace the window selects (the one the folder
/// already has) and the commands to carry out.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    pub select: Option<String>,
    pub effects: Vec<Effect>,
}

fn is_separator(character: char) -> bool {
    character == '/' || character == '\\'
}

/// A path as the engine takes it: trimmed, absolute, without a trailing separator (a disk's root
/// keeps its own).
pub fn resolve_path(typed: &str) -> Result<String, FolderPathProblem> {
    let path = typed.trim();
    if path.is_empty() {
        return Err(FolderPathProblem::Empty);
    }
    if !is_absolute(path) {
        return Err(FolderPathProblem::NotAbsolute);
    }
    let mut kept = path;
    while kept.len() > 1
        && kept.ends_with(is_separator)
        && !kept.ends_with(":\\")
        && !kept.ends_with(":/")
    {
        kept = &kept[..kept.len() - 1];
    }
    Ok(kept.to_owned())
}

fn is_absolute(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with("\\\\") {
        return true;
    }
    let mut characters = path.chars();
    matches!(
        (characters.next(), characters.next(), characters.next()),
        (Some(drive), Some(':'), Some(separator)) if drive.is_alphabetic() && is_separator(separator)
    )
}

/// The last component of a path, which names the workspace made for it. A path that starts with
/// `/` is read by `/` alone, since a backslash is a character of its names.
pub fn name_of(path: &str) -> String {
    let posix = path.starts_with('/');
    path.split(|character: char| character == '/' || (!posix && is_separator(character)))
        .rfind(|part| !part.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// The name to save for a rename, or `None` while it is blank or unchanged.
pub fn submission(typed: &str, current: &str) -> Option<String> {
    let name = typed.trim();
    (!name.is_empty() && name != current).then(|| name.to_owned())
}

/// What is being renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameTarget {
    Workspace(String),
    Pane(String),
}

/// The workspace selected after `closed` goes: the one after it, or the one before it when it was
/// last, as in a browser. `None` when it was the only one, or is not listed.
pub(super) fn selection_after_closing(order: &[String], closed: &str) -> Option<String> {
    let index = order.iter().position(|id| id == closed)?;
    order
        .get(index + 1)
        .or_else(|| index.checked_sub(1).and_then(|before| order.get(before)))
        .cloned()
}

impl State {
    /// Selects a workspace and focuses the pane the person left there (`pane_to_return_to`). It
    /// reads and writes only this replica: every workspace's panes already hold their screens, so
    /// the new workspace draws at once and the engine is told afterwards.
    pub fn select_workspace(&mut self, workspace_id: &str) {
        self.counting_moves(|state| state.show_workspace(workspace_id));
    }

    pub fn focus_pane(&mut self, pane_id: &str) {
        self.counting_moves(|state| state.show_pane(pane_id));
    }

    /// Runs what the person asked for and counts it as a move when it changed where they are.
    fn counting_moves(&mut self, go: impl FnOnce(&mut Self)) {
        let before = (self.selected_workspace.clone(), self.focused_pane.clone());
        go(self);
        if before != (self.selected_workspace.clone(), self.focused_pane.clone()) {
            self.person_moved();
        }
    }

    fn show_workspace(&mut self, workspace_id: &str) {
        if self
            .workspaces
            .iter()
            .any(|workspace| workspace.workspace_id == workspace_id)
        {
            self.selected_workspace = Some(workspace_id.to_owned());
            self.focused_pane = None;
            match self.pane_to_return_to(workspace_id) {
                Some(pane_id) => self.show_pane(&pane_id),
                None => self.settle_agent_windows(),
            }
        }
    }

    /// As [`State::focus_pane`], for a pane that an answer of the engine puts in front: it is not
    /// a move of the person, so what else is on its way still arrives where they are.
    pub fn show_pane(&mut self, pane_id: &str) {
        if let Some(pane) = self.panes.iter().find(|pane| pane.pane_id == pane_id) {
            self.selected_workspace = Some(pane.workspace_id.clone());
            self.focused_pane = Some(pane_id.to_owned());
            self.editors.activated(pane);
            self.remember_focus();
            self.settle_agent_windows();
        }
    }

    /// Tells each agent's replica whether it keeps its whole conversation: the panes of the
    /// selected workspace do, and the rest hold the small window.
    ///
    /// This is wider than what the person has seen (`State::is_seen`, the panes the window draws)
    /// on purpose. A look at another place, or at one zoomed pane, must not drop the transcripts of
    /// the workspace and read them again on the way back, while a reply that ends there was not
    /// seen.
    pub(crate) fn settle_agent_windows(&mut self) {
        let selected = self.selected_workspace.as_deref();
        for pane in &self.panes {
            if let Some(view) = self.agents.get_mut(&pane.pane_id) {
                view.set_shown(selected == Some(pane.workspace_id.as_str()) || view.is_followed());
            }
        }
        self.settle_unseen();
    }

    /// The request that renames `target` to `typed`, or `None` when that is blank or the name it
    /// has now. Breaks inside `typed` are replaced by blanks.
    pub fn rename_request(&self, target: &RenameTarget, typed: &str) -> Option<Command> {
        let typed = typed.replace(['\n', '\r'], " ");
        match target {
            RenameTarget::Workspace(id) => {
                let current = self.workspace(id).map(|workspace| workspace.name.as_str());
                submission(&typed, current.unwrap_or_default()).map(|name| {
                    Command::RenameWorkspace {
                        workspace_id: id.clone(),
                        name,
                    }
                })
            }
            RenameTarget::Pane(id) => {
                let current = self.pane(id).map(|pane| pane.name.as_str());
                submission(&typed, current.unwrap_or_default()).map(|name| Command::RenamePane {
                    pane_id: id.clone(),
                    name,
                })
            }
        }
    }

    /// What opening the folder at `path` does, or why it cannot be opened.
    pub fn open_folder(&self, path: &str) -> Result<FolderOpening, FolderPathProblem> {
        let path = resolve_path(path)?;
        Ok(match self.workspaces.iter().find(|w| w.path == path) {
            Some(workspace) => FolderOpening::Existing(workspace.workspace_id.clone()),
            None => FolderOpening::New {
                name: name_of(&path),
                path,
            },
        })
    }

    /// The folders the person works in: the roots of the workspaces in their order, then the
    /// folders panes run in that are not a root, each once.
    pub fn recent_folders(&self) -> Vec<RecentFolder> {
        let mut folders: Vec<RecentFolder> = Vec::new();
        let roots = self
            .workspaces
            .iter()
            .map(|workspace| (&workspace.path, Some(workspace.workspace_id.clone())));
        let runs = self.panes.iter().map(|pane| (&pane.cwd, None));
        for (path, workspace_id) in roots.chain(runs) {
            if !path.is_empty() && !folders.iter().any(|folder| &folder.path == path) {
                folders.push(RecentFolder {
                    name: name_of(path),
                    path: path.clone(),
                    workspace_id,
                });
            }
        }
        folders
    }

    /// The "Start with an agent" form as it opens: the folder of the selected workspace, and the
    /// agent the Mac would preselect.
    pub fn new_agent_form(&self) -> NewAgent {
        let mut form = NewAgent {
            directory: self
                .selected_workspace()
                .map(|workspace| workspace.path.clone())
                .unwrap_or_default(),
            ..NewAgent::default()
        };
        self.choose_agent(&mut form);
        form
    }

    /// Keeps the agent of `form` while the engine lists it as able to start; otherwise takes the
    /// one the person prefers or the one that was ready most recently. The list changes while the
    /// form is open.
    pub fn choose_agent(&self, form: &mut NewAgent) {
        form.keep_or_choose_harness(
            &self.harnesses,
            self.preferences.preferred_harness.as_deref(),
        );
    }

    /// Starts an agent as the Mac's new-pane form does: in the workspace of the form's folder
    /// (made first when the folder has none), running its harness, and sent the first message
    /// once its pane is here. Says why it cannot start when the form does not allow it.
    pub fn start_agent(&mut self, ticket: u64, form: &NewAgent) -> Result<Started, &'static str> {
        if let Some(blocker) = form.blocker(&self.harnesses) {
            return Err(blocker.explanation());
        }
        let opening = self
            .open_folder(&form.directory)
            .map_err(FolderPathProblem::explanation)?;
        Ok(self.begin_start(ticket, form, opening))
    }

    pub(super) fn begin_start(
        &mut self,
        ticket: u64,
        form: &NewAgent,
        opening: FolderOpening,
    ) -> Started {
        self.dismiss_problem();
        let harness = form.harness.clone();
        let acknowledged = self.acknowledged_package(&harness);
        match opening {
            FolderOpening::Existing(workspace_id) => {
                self.select_workspace(&workspace_id);
                self.expect_open(ticket, &workspace_id);
                if let Some(expected) = self.expected.last_mut() {
                    expected.start = Some(form.clone());
                }
                Started {
                    select: Some(workspace_id.clone()),
                    effects: vec![Effect::Send(Command::CreateAgent {
                        workspace_id,
                        harness,
                        acknowledged,
                        cwd: None,
                        ticket,
                    })],
                }
            }
            FolderOpening::New { name, path } => {
                self.expect_workspace(ticket);
                self.starts.insert(ticket, form.clone());
                Started {
                    select: None,
                    effects: vec![Effect::Send(Command::CreateWorkspace {
                        name,
                        path,
                        ticket,
                    })],
                }
            }
        }
    }

    /// [`State::start_agent`] for the form's Enter: when the form does not allow it, the person
    /// is told why.
    pub fn submit_start(&mut self, ticket: u64, form: &NewAgent) -> Option<Started> {
        match self.start_agent(ticket, form) {
            Ok(started) => Some(started),
            Err(reason) => {
                self.report(problem::kind::NEW_AGENT_REFUSED, reason);
                None
            }
        }
    }

    /// The package the person acknowledges by starting `harness` from the picker that showed its
    /// notice (see `harness_picker::acknowledged_package`).
    pub fn acknowledged_package(&self, harness: &str) -> Option<String> {
        crate::harness_picker::acknowledged_package(
            self.harnesses.iter().find(|item| item.id == harness),
        )
    }

    /// The requests in flight are lost with the connection; an agent that was starting is kept
    /// for the window to take back to its form.
    pub(super) fn forget_requests(&mut self) {
        self.forget_pending();
        let waiting = self.starts.drain().map(|(_, form)| form);
        let opening = self
            .expected
            .drain(..)
            .filter_map(|expected| expected.start);
        if let Some(form) = waiting.chain(opening).last() {
            self.failed_start = Some(form);
        }
    }

    /// Request `ticket` to open a pane or a workspace failed: nothing waits for it any more.
    pub(super) fn fail_request(&mut self, ticket: u64) {
        self.pending.asked_at.remove(&ticket);
        let opening = self
            .expected
            .iter()
            .position(|expected| expected.ticket == ticket)
            .and_then(|at| self.expected.remove(at).start);
        if let Some(form) = opening.or_else(|| self.starts.remove(&ticket)) {
            self.failed_start = Some(form);
        }
    }

    /// The agent that could not start, with what the person typed, once. The person is told that
    /// the message is back in the form, keeping the engine's reason when one was given.
    pub fn take_failed_start(&mut self) -> Option<NewAgent> {
        let form = self.failed_start.take()?;
        let back = "Your message is back in the form.";
        let text = match self
            .problem
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
        {
            Some(reason) if reason.ends_with(back) => reason.to_owned(),
            Some(reason) if reason.ends_with(['.', '!', '?']) => format!("{reason} {back}"),
            Some(reason) => format!("{reason}. {back}"),
            None => format!("The agent could not start. {back}"),
        };
        self.report(problem::kind::AGENT_NOT_STARTED, text);
        Some(form)
    }

    /// The engine made the workspace that request `ticket` asked for: it is selected and a
    /// terminal opens in its folder, as the Mac does when a folder is chosen for a pane, or the
    /// agent that was waiting for the workspace starts.
    pub(crate) fn workspace_opened(&mut self, ticket: u64, workspace: Workspace) -> Vec<Effect> {
        let workspace_id = workspace.workspace_id.clone();
        let cwd = Some(workspace.path.clone());
        let asked_at = self.pending.asked_at.remove(&ticket);
        let asked_at = asked_at.unwrap_or(self.pending.moves);
        self.upsert_workspace(workspace);
        if asked_at == self.pending.moves {
            self.show_workspace(&workspace_id);
        }
        self.expect_open(ticket, &workspace_id);
        if let Some(expected) = self.expected.last_mut() {
            expected.asked_at = asked_at;
        }
        let command = match self.starts.remove(&ticket) {
            Some(start) => {
                let harness = start.harness.clone();
                let acknowledged = self.acknowledged_package(&harness);
                if let Some(expected) = self.expected.last_mut() {
                    expected.start = Some(start);
                }
                Command::CreateAgent {
                    workspace_id,
                    harness,
                    acknowledged,
                    cwd,
                    ticket,
                }
            }
            None => Command::CreateTerminal {
                workspace_id,
                harness: None,
                cwd,
                size: None,
                ticket,
            },
        };
        vec![Effect::Send(command)]
    }
}

#[cfg(test)]
mod tests;
