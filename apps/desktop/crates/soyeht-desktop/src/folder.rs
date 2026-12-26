//! Opening a folder as a workspace: the platform's folder dialog, or with another machine in view
//! the picker of that machine's folders (`folder_flow`), then either the workspace the folder
//! already has or a new one. The rules (its name, the workspace it reuses) are
//! `soyeht_client::state::FolderOpening`, the ones the Mac applies to a folder chosen for a pane.

use crate::{folder_flow, workbench::Workbench};
use gpui::{Context, PathPromptOptions, Window, actions};
use soyeht_client::state::problem::kind;
use soyeht_client::{
    Command, Connection,
    machines::{self, FolderChooser},
    state::FolderOpening,
};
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
        let choose = soyeht_protocol::client_policy::FOLDER_PICKER_CHOOSE;
        self.pick_folder(choose, Self::open_folder_path, cx);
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

    /// Where a folder is chosen with the machine in view.
    fn folder_chooser(&self) -> FolderChooser {
        machines::folder_chooser(self.machines.in_view(), self.state.lists_folders())
    }

    /// Why no folder can be chosen: the machine in view is another one, and its engine does not
    /// list its folders.
    pub(crate) fn folder_refusal(&self) -> Option<&'static str> {
        match self.folder_chooser() {
            FolderChooser::Unavailable(words) => Some(words),
            FolderChooser::System | FolderChooser::Engine => None,
        }
    }

    /// Shows the picker of folders, the platform's one labelled `prompt` or, with another machine
    /// in view, the list its engine gives, and hands the folder chosen to `chosen`. A cancelled
    /// picker does nothing. A folder of this computer is never offered for another machine: where
    /// its folders cannot be listed, this says so (`folder_refusal`).
    pub(crate) fn pick_folder(
        &mut self,
        prompt: &'static str,
        chosen: Chosen,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        let chooser = self.folder_chooser();
        if let FolderChooser::Unavailable(words) = chooser {
            self.state.report(kind::FOLDER_NOT_CHOOSABLE, words);
            cx.notify();
            return;
        }
        if !self.require_connection(cx) {
            return;
        }
        if chooser == FolderChooser::Engine {
            folder_flow::open(self, chosen, cx);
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
        self.close_menu(cx);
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

    #[gpui::test]
    fn the_new_pane_menu_says_why_it_opens_no_web_page_for_another_machine(
        cx: &mut TestAppContext,
    ) {
        for remote in [true, false] {
            let workbench = testing::window(cx, remote);
            workbench.update(cx, |this, cx| this.toggle_menu(Menu::NewPane, cx));
            // Only a system that draws web panes has the row at all.
            let said = testing::draws(cx, &workbench, "web-refusal");
            assert_eq!(said, remote && soyeht_webview::supported());
        }
    }

    #[gpui::test]
    fn the_start_form_of_another_machine_names_it(cx: &mut TestAppContext) {
        for remote in [true, false] {
            let workbench = testing::window(cx, remote);
            workbench.update(cx, Workbench::open_start);
            assert_eq!(testing::draws(cx, &workbench, "start-machine-box"), remote);
        }
    }

    #[gpui::test]
    fn a_terminal_of_another_machine_is_not_shortened_with_this_computers_home(
        cx: &mut TestAppContext,
    ) {
        let home = std::env::home_dir().unwrap().display().to_string();
        // The selectors of the line, which `debug_bounds` takes for the whole run.
        let whole: &'static str = format!("folder-line-{home}/proj").leak();
        for remote in [true, false] {
            let workbench = testing::window(cx, remote);
            let mut under_home = testing::snapshot("terminal");
            under_home.panes[0].cwd = format!("{home}/proj");
            workbench.update(cx, |this, cx| {
                testing::tell(this, vec![Event::Connected(under_home)], cx);
            });
            assert_eq!(testing::draws(cx, &workbench, whole), remote);
            assert_eq!(
                testing::draws(cx, &workbench, "folder-line-~/proj"),
                !remote
            );
        }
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
