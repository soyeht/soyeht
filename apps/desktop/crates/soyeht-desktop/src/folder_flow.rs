//! The picker of another machine's folders while it is open (contract 22, section 7): the machine
//! in view lists them (`folder.list`), and the folder chosen goes where this computer's folder
//! dialog would have sent it. The rules of the list are `soyeht_client::folder_picker`; the sheet
//! is `views::folder_picker`.
//!
//! The picker is of the machine in view when it opened: it closes when another comes into view, so
//! that an answer that arrives after that opens nothing.

use crate::{folder::Chosen, workbench::Workbench};
use gpui::{Context, Keystroke, ScrollStrategy, UniformListScrollHandle};
use soyeht_client::{Command, folder_picker::FolderPicker};
use soyeht_protocol::FolderListResult;
use std::path::Path;

/// The picker and what its folder is for.
pub(crate) struct FolderChoice {
    pub picker: FolderPicker,
    chosen: Chosen,
    /// The list's scroll, which follows the highlight.
    pub scroll: UniformListScrollHandle,
}

/// What a press on the picker asks of it, given the number of the request it may make.
type Ask = fn(&mut FolderPicker, u64) -> Option<Command>;

impl Workbench {
    /// Opens the picker on the home folder of the machine in view, for `chosen`.
    pub(crate) fn open_folder_picker(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        let (picker, command) = FolderPicker::open(self.next_ticket());
        self.folder_choice = Some(FolderChoice {
            picker,
            chosen,
            scroll: UniformListScrollHandle::new(),
        });
        self.ask_folders(command, cx);
    }

    pub(crate) fn close_folder_picker(&mut self, cx: &mut Context<Self>) {
        self.folder_choice = None;
        cx.notify();
    }

    pub(crate) fn enter_folder(&mut self, row: usize, cx: &mut Context<Self>) {
        let ticket = self.next_ticket();
        if let Some(command) = self
            .folder_choice
            .as_mut()
            .and_then(|choice| choice.picker.enter(row, ticket))
        {
            self.ask_folders(command, cx);
        }
    }

    pub(crate) fn folder_up(&mut self, cx: &mut Context<Self>) {
        self.ask_picker(FolderPicker::up, cx);
    }

    pub(crate) fn list_home_again(&mut self, cx: &mut Context<Self>) {
        self.ask_picker(FolderPicker::try_again, cx);
    }

    fn ask_picker(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let ticket = self.next_ticket();
        if let Some(command) = self
            .folder_choice
            .as_mut()
            .and_then(|choice| ask(&mut choice.picker, ticket))
        {
            self.ask_folders(command, cx);
        }
    }

    /// Sends what the picker asks. A queue that refuses it answers the picker at once.
    fn ask_folders(&mut self, command: Command, cx: &mut Context<Self>) {
        let refusal = command.failure(&soyeht_client::Error::Busy);
        if !self.send(command)
            && let Some(event) = refusal
        {
            self.apply(vec![event], cx);
        }
        cx.notify();
    }

    /// The engine listed the folders of request `ticket`.
    pub(crate) fn folders_listed(&mut self, ticket: u64, listing: FolderListResult) {
        if let Some(choice) = &mut self.folder_choice
            && choice.picker.listed(ticket, listing)
        {
            choice
                .scroll
                .scroll_to_item(choice.picker.row(), ScrollStrategy::Nearest);
        }
    }

    pub(crate) fn folders_not_listed(&mut self, ticket: u64, why: &'static str) {
        if let Some(choice) = &mut self.folder_choice {
            choice.picker.failed(ticket, why);
        }
    }

    /// "Choose": the folder shown goes to what the picker was opened for. It stays open while the
    /// machine is out of reach.
    pub(crate) fn choose_listed_folder(&mut self, cx: &mut Context<Self>) {
        let Some((folder, chosen)) = self
            .folder_choice
            .as_ref()
            .and_then(|choice| Some((choice.picker.folder()?.to_owned(), choice.chosen)))
        else {
            return;
        };
        if !self.require_connection(cx) {
            return;
        }
        self.folder_choice = None;
        chosen(self, Path::new(&folder), cx);
        cx.notify();
    }

    /// The keys while the picker is open: they are all its own.
    pub(crate) fn folder_picker_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        match keystroke.key.as_str() {
            "escape" => self.close_folder_picker(cx),
            "up" => self.step_folder(-1, cx),
            "down" => self.step_folder(1, cx),
            "enter" | "right" => {
                if let Some(row) = self
                    .folder_choice
                    .as_ref()
                    .map(|choice| choice.picker.row())
                {
                    self.enter_folder(row, cx);
                }
            }
            "left" | "backspace" => self.folder_up(cx),
            _ => {}
        }
    }

    fn step_folder(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(choice) = &mut self.folder_choice {
            choice.picker.step(by);
            choice
                .scroll
                .scroll_to_item(choice.picker.row(), ScrollStrategy::Nearest);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests;
