//! Opening a folder as a workspace: the platform's folder picker, then either the workspace the
//! folder already has or a new one. The rules (its name, the workspace it reuses) are
//! `soyeht_client::state::FolderOpening`, the ones the Mac applies to a folder chosen for a pane.

use crate::workbench::Workbench;
use gpui::{Context, PathPromptOptions, Window, actions};
use soyeht_client::state::problem::kind;
use soyeht_client::{Command, Connection, machines, state::FolderOpening};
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

    /// Why this computer's folder dialog is not shown: the machine in view is another one, and the
    /// window has no list of its folders yet.
    pub(crate) fn folder_refusal(&self) -> Option<&'static str> {
        machines::folder_dialog_refusal(self.machines.in_view())
    }

    /// Shows the platform's folder picker, labelled `prompt`, and hands the folder it returns to
    /// `chosen`. A cancelled picker does nothing. With another machine in view it shows none and
    /// says why (`folder_refusal`): a folder of this computer is not one of that machine.
    pub(crate) fn pick_folder(
        &mut self,
        prompt: &'static str,
        chosen: Chosen,
        cx: &mut Context<Self>,
    ) {
        self.menus.close();
        if let Some(words) = self.folder_refusal() {
            self.state.report(kind::FOLDER_NOT_CHOOSABLE, words);
            cx.notify();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_menu::Menu, workbench::machines::testing};
    use gpui::{Entity, TestAppContext};
    use soyeht_client::{Event, Snapshot};
    use soyeht_protocol::client_policy::MACHINE_FOLDER_NOT_CHOOSABLE;

    /// No dialog was shown and the failure line says why.
    fn assert_refused(workbench: &Entity<Workbench>, cx: &TestAppContext) {
        assert!(!cx.did_prompt_for_paths());
        let said = cx.read(|cx| workbench.read(cx).state.problem().map(str::to_owned));
        assert_eq!(said.as_deref(), Some(MACHINE_FOLDER_NOT_CHOOSABLE));
    }

    #[gpui::test]
    fn no_way_to_a_folder_dialog_shows_it_with_another_machine_in_view(cx: &mut TestAppContext) {
        // The welcome's button and the "+" menu's row, then the start form's chip.
        let ways: [fn(&mut Workbench, &mut Context<Workbench>); 2] =
            [Workbench::choose_folder, Workbench::choose_start_folder];
        for way in ways {
            let workbench = testing::window(cx, true);
            workbench.update(cx, way);
            assert_refused(&workbench, cx);
        }
        let workbench = testing::window(cx, false);
        workbench.update(cx, Workbench::choose_folder);
        assert!(cx.did_prompt_for_paths());
    }

    #[gpui::test]
    fn the_menus_action_shows_no_dialog_either(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, true);
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            workbench.update(cx, |this, cx| {
                this.open_folder_action(&OpenFolder, window, cx);
            });
        });
        assert_refused(&workbench, cx);
    }

    /// Whether the window that `prepare` leads to draws the line that says why no folder can be
    /// chosen.
    fn says_why(
        cx: &mut TestAppContext,
        remote: bool,
        prepare: fn(&mut Workbench, &mut Context<Workbench>),
    ) -> bool {
        let workbench = testing::window(cx, remote);
        workbench.update(cx, prepare);
        testing::draws(cx, &workbench, "folder-refusal")
    }

    #[gpui::test]
    fn the_welcome_says_why_it_has_no_folder_button_for_another_machine(cx: &mut TestAppContext) {
        let empty = |this: &mut Workbench, cx: &mut Context<Workbench>| {
            this.apply(vec![Event::Connected(Snapshot::default())], cx);
        };
        assert!(says_why(cx, true, empty));
        assert!(!says_why(cx, false, empty));
    }

    #[gpui::test]
    fn the_new_pane_menu_says_why_it_has_no_folder_row_for_another_machine(
        cx: &mut TestAppContext,
    ) {
        let menu = |this: &mut Workbench, cx: &mut Context<Workbench>| {
            this.toggle_menu(Menu::NewPane, cx);
        };
        assert!(says_why(cx, true, menu));
        assert!(!says_why(cx, false, menu));
    }

    #[gpui::test]
    fn the_start_forms_folders_say_why_none_can_be_chosen_for_another_machine(
        cx: &mut TestAppContext,
    ) {
        let folders = |this: &mut Workbench, cx: &mut Context<Workbench>| {
            this.open_start(cx);
            this.toggle_menu(Menu::StartFolder, cx);
        };
        assert!(says_why(cx, true, folders));
        assert!(!says_why(cx, false, folders));
        // With no folder chosen the line under the form says it too.
        let none = |this: &mut Workbench, cx: &mut Context<Workbench>| {
            this.open_start(cx);
            this.set_start_folder("", cx);
        };
        assert!(says_why(cx, true, none));
        assert!(!says_why(cx, false, none));
    }
}
