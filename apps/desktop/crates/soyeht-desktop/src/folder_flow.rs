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
    picker: FolderPicker,
    chosen: Chosen,
    /// The list's scroll, which follows the highlight.
    scroll: UniformListScrollHandle,
}

impl FolderChoice {
    pub(crate) fn picker(&self) -> &FolderPicker {
        &self.picker
    }

    pub(crate) fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    fn show_highlight(&self) {
        self.scroll
            .scroll_to_item(self.picker.row(), ScrollStrategy::Nearest);
    }
}

/// Opens the picker on the home folder of the machine in view, for `chosen`.
pub(crate) fn open(window: &mut Workbench, chosen: Chosen, cx: &mut Context<Workbench>) {
    let (picker, command) = FolderPicker::open(window.next_ticket());
    window.folder_choice = Some(FolderChoice {
        picker,
        chosen,
        scroll: UniformListScrollHandle::new(),
    });
    send(window, command, cx);
}

pub(crate) fn close(window: &mut Workbench, cx: &mut Context<Workbench>) {
    window.folder_choice = None;
    cx.notify();
}

/// Goes into the folder at `row` of the list.
pub(crate) fn enter(window: &mut Workbench, row: usize, cx: &mut Context<Workbench>) {
    ask(window, |picker, ticket| picker.enter(row, ticket), cx);
}

pub(crate) fn up(window: &mut Workbench, cx: &mut Context<Workbench>) {
    ask(window, FolderPicker::up, cx);
}

/// Asks for the home folder again when nothing could be listed.
pub(crate) fn again(window: &mut Workbench, cx: &mut Context<Workbench>) {
    ask(window, FolderPicker::try_again, cx);
}

/// Sends what `next` asks of the picker, given the number of the request it may make.
fn ask(
    window: &mut Workbench,
    next: impl FnOnce(&mut FolderPicker, u64) -> Option<Command>,
    cx: &mut Context<Workbench>,
) {
    let ticket = window.next_ticket();
    let command = window
        .folder_choice
        .as_mut()
        .and_then(|choice| next(&mut choice.picker, ticket));
    if let Some(command) = command {
        send(window, command, cx);
    }
}

/// Sends a request of the picker. A queue that refuses it answers the picker at once.
fn send(window: &mut Workbench, command: Command, cx: &mut Context<Workbench>) {
    let refusal = command.failure(&soyeht_client::Error::Busy);
    if !window.send(command)
        && let Some(event) = refusal
    {
        window.apply(vec![event], cx);
    }
    cx.notify();
}

/// The engine listed the folders of request `ticket`.
pub(crate) fn listed(window: &mut Workbench, ticket: u64, listing: FolderListResult) {
    if let Some(choice) = &mut window.folder_choice
        && choice.picker.listed(ticket, listing)
    {
        choice.show_highlight();
    }
}

pub(crate) fn not_listed(window: &mut Workbench, ticket: u64, why: &'static str) {
    if let Some(choice) = &mut window.folder_choice {
        choice.picker.failed(ticket, why);
    }
}

/// "Choose": the folder shown goes to what the picker was opened for. It stays open while the
/// machine is out of reach.
pub(crate) fn choose(window: &mut Workbench, cx: &mut Context<Workbench>) {
    let Some((folder, chosen)) = window
        .folder_choice
        .as_ref()
        .and_then(|choice| Some((choice.picker.folder()?.to_owned(), choice.chosen)))
    else {
        return;
    };
    if !window.require_connection(cx) {
        return;
    }
    window.folder_choice = None;
    chosen(window, Path::new(&folder), cx);
    cx.notify();
}

/// The keys while the picker is open: they are all its own.
pub(crate) fn key(window: &mut Workbench, keystroke: &Keystroke, cx: &mut Context<Workbench>) {
    // A chord is not one of these keys: the one that chooses is bound apart, and where a system
    // writes it otherwise it must not open a folder instead.
    if keystroke.modifiers.modified() {
        return;
    }
    match keystroke.key.as_str() {
        "escape" => close(window, cx),
        "up" => step(window, -1, cx),
        "down" => step(window, 1, cx),
        "enter" | "right" => {
            let row = window
                .folder_choice
                .as_ref()
                .map(|choice| choice.picker.row());
            if let Some(row) = row {
                enter(window, row, cx);
            }
        }
        "left" | "backspace" => up(window, cx),
        _ => {}
    }
}

/// Moves the highlight `by` rows.
fn step(window: &mut Workbench, by: isize, cx: &mut Context<Workbench>) {
    if let Some(choice) = &mut window.folder_choice {
        choice.picker.step(by);
        choice.show_highlight();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
