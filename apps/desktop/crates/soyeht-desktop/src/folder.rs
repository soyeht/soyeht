//! Opening a folder as a workspace: the platform's folder picker, then either the workspace the
//! folder already has or a new one. The rules (its name, the workspace it reuses) are
//! `soyeht_client::state::FolderOpening`, the ones the Mac applies to a folder chosen for a pane.

use crate::workbench::{Workbench, machines::limits};
use gpui::{Context, PathPromptOptions, Window, actions};
use soyeht_client::state::problem::kind;
use soyeht_client::{Command, Connection, state::FolderOpening};
use std::path::{Path, PathBuf};

actions!(soyeht, [OpenFolder]);

/// What the picker answered: the folders chosen, none when it was cancelled, or why it could not
/// open.
type Picked = Result<Option<Vec<PathBuf>>, String>;

/// What a chosen folder is for.
pub(crate) type Chosen = fn(&mut Workbench, &Path, &mut Context<Workbench>);

impl Workbench {
    pub(crate) fn open_folder_action(
        &mut self,
        _: &OpenFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet_is_modal() {
            return;
        }
        self.choose_folder(cx);
    }

    /// Shows the platform's folder picker and opens what it returns.
    pub(crate) fn choose_folder(&mut self, cx: &mut Context<Self>) {
        self.pick_folder("Open", Self::open_folder_path, cx);
    }

    /// Says so and returns false while the engine is not connected: nothing that needs it can
    /// start.
    pub(crate) fn require_connection(&mut self, cx: &mut Context<Self>) -> bool {
        let connected = self.state.connection == Connection::Connected;
        if !connected {
            self.state.report_disconnected();
            cx.notify();
        }
        connected
    }

    /// Shows the platform's folder picker, labelled `prompt`, and hands the folder it returns to
    /// `chosen`. A cancelled picker does nothing.
    pub(crate) fn pick_folder(
        &mut self,
        prompt: &'static str,
        chosen: Chosen,
        cx: &mut Context<Self>,
    ) {
        self.menus.close();
        // The platform's picker lists this computer's folders, and a path is a path on the engine's
        // machine (contract 22, section 7): the folders of another machine are not chosen with it.
        if !self.machines.in_view_is_local() {
            limits::refuse(
                self,
                "Choosing a folder on another machine is not available in this window yet.",
                cx,
            );
            return;
        }
        if !self.require_connection(cx) {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let machine = self.machines.in_view().clone();
        cx.spawn(async move |this, cx| {
            // A picker dropped before it answered is a cancelled one.
            let answer: Picked = picker
                .await
                .map_or(Ok(None), |answer| answer.map_err(|error| error.to_string()));
            // The window closed while the picker was open: nothing is left to open it in.
            let Ok(()) = this.update(cx, |this, cx| {
                // A folder is a path on the machine it was asked for: not one of another in view now.
                if this.machines.in_view() == &machine {
                    this.folder_chosen(answer, chosen, cx);
                }
            }) else {
                return;
            };
        })
        .detach();
    }

    fn folder_chosen(&mut self, answer: Picked, chosen: Chosen, cx: &mut Context<Self>) {
        match answer {
            Ok(Some(folders)) => {
                if let Some(folder) = folders.first() {
                    chosen(self, folder, cx);
                }
            }
            Ok(None) => {}
            Err(reason) => {
                self.state.report(
                    kind::FOLDER_PICKER_FAILED,
                    format!("Couldn't open the folder picker. {reason}"),
                );
                cx.notify();
            }
        }
    }

    /// Opens `folder`: its workspace when it has one (with a terminal if that has no pane), else
    /// a new workspace, which gets a terminal once the engine has made it.
    pub(crate) fn open_folder_path(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let Some(path) = folder.to_str() else {
            self.state.report_folder_name_not_text();
            cx.notify();
            return;
        };
        self.menus.close();
        match self.state.open_folder(path) {
            Ok(FolderOpening::Existing(workspace_id)) => {
                self.select_workspace(&workspace_id, cx);
                if self.state.panes_of(&workspace_id).next().is_none() {
                    self.open_pane(None, cx);
                }
            }
            Ok(FolderOpening::New { name, path }) => {
                let ticket = self.next_ticket();
                self.send(Command::CreateWorkspace { name, path, ticket });
                cx.notify();
            }
            Err(problem) => {
                self.state
                    .report(kind::FOLDER_PATH_INVALID, problem.explanation());
                cx.notify();
            }
        }
    }
}
