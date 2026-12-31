//! Opening and closing workspaces and panes.

use super::{NewTerminal, Workbench};
use crate::destination::Destination;
use gpui::{Context, Window};
use soyeht_client::{
    Command, Effect, Event,
    pane_close::{self, Closing},
};

impl Workbench {
    pub(crate) fn select_workspace(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let previous = self.state.selected_workspace_id();
        self.hide_start();
        self.state.select_workspace(workspace_id);
        if self.state.selected_workspace_id() != previous {
            self.tasks_ui.workspace_changed(cx);
        }
        self.announce_focus();
        self.close_menu(cx);
        self.focus_pane_or_window(cx);
        self.stage.reveal.clone_from(&self.focus_request);
        cx.notify();
    }

    /// The close button of a workspace tab: it asks first when the workspace holds a pane, since
    /// they close with it, as the Mac and the iPhone do (`pane_close::workspace_confirmation`).
    pub(crate) fn request_close_workspace(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        if self.state.is_closing(workspace_id) {
            return;
        }
        self.close_menu(cx);
        // The files whose edits the close would lose, which the question names.
        let losing = self.state.panes_asked_about(workspace_id);
        match self.state.workspace_close_question(workspace_id, &losing) {
            Some(Closing::Confirm { .. }) => {
                self.closing_workspace = Some((workspace_id.to_owned(), losing));
            }
            _ => self.close_workspace(workspace_id, &losing, cx),
        }
        cx.notify();
    }

    /// The answer to the question closing a workspace asked.
    pub(crate) fn answer_workspace_close(&mut self, close: bool, cx: &mut Context<Self>) {
        if let Some((workspace_id, losing)) = self.closing_workspace.take()
            && close
        {
            self.close_workspace(&workspace_id, &losing, cx);
        }
        cx.notify();
    }

    /// Closes a workspace after what was typed in its documents has reached the engine; the
    /// edits of the panes of `losing` are lost with it.
    fn close_workspace(&mut self, workspace_id: &str, losing: &[String], cx: &mut Context<Self>) {
        let effects = self.state.close_workspace_effects(workspace_id, losing);
        self.run_effects(effects);
        cx.notify();
    }

    /// Closes a pane. An editor pane is a tab, and goes only after its edits have reached the
    /// engine, which keeps the draft.
    pub(crate) fn close_pane(&mut self, pane_id: &str) {
        let effects = self.state.close_pane_effects(pane_id);
        self.run_effects(effects);
    }

    /// The close button of a pane: a text or a screenplay asks when it has edits not saved, a
    /// pane that runs a process (a terminal, an agent) always asks, as the Mac does, and the
    /// rest close at once.
    pub(crate) fn request_close_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        if self.state.is_closing(pane_id) {
            return;
        }
        if self.asks_about_the_file(pane_id, cx) {
            return;
        }
        if self.is_document(pane_id) {
            self.request_close_writing(pane_id, cx);
            return;
        }
        let Some(pane) = self.state.pane(pane_id) else {
            return;
        };
        let closing = pane_close::confirmation(&pane.mode, &pane.name);
        self.ask_before_closing(pane_id, closing, cx);
    }

    /// Closes the pane at once, or shows the question that has to be answered first.
    pub(crate) fn ask_before_closing(
        &mut self,
        pane_id: &str,
        closing: Closing,
        cx: &mut Context<Self>,
    ) {
        match closing {
            Closing::Immediately => self.close_pane(pane_id),
            asked => {
                let ui = self.panes.of(pane_id);
                ui.closing = Some(asked);
                ui.closing_loses = false;
            }
        }
        cx.notify();
    }

    /// Shows the question before a pane loses what the engine does not have, when its file asks
    /// for one, on the pane itself: a tab that is not showing is shown. False when there is
    /// nothing to ask.
    fn asks_about_the_file(&mut self, pane_id: &str, cx: &mut Context<Self>) -> bool {
        let Some((question, loses)) = self.state.file_close_question(pane_id) else {
            return false;
        };
        let ui = self.panes.of(pane_id);
        ui.closing = Some(question);
        ui.closing_loses = loses;
        self.run_effect(Effect::FocusPane(pane_id.to_owned()));
        cx.notify();
        true
    }

    /// Asks before the avatar pane's conversation is started over.
    pub(crate) fn ask_before_starting_over(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        self.panes.of(pane_id).starting_over = true;
        cx.notify();
    }

    /// The answer to the question starting over asked.
    pub(crate) fn answer_start_over(&mut self, pane_id: &str, start: bool, cx: &mut Context<Self>) {
        self.panes.of(pane_id).starting_over = false;
        if start {
            self.send(Command::ResetConversation {
                pane_id: pane_id.to_owned(),
            });
        }
        cx.notify();
    }

    /// The answer to the question closing asked.
    pub(crate) fn answer_close(&mut self, pane_id: &str, close: bool, cx: &mut Context<Self>) {
        let ui = self.panes.of(pane_id);
        ui.closing = None;
        let losing = std::mem::take(&mut ui.closing_loses);
        if close && losing {
            let effects = self.state.close_losing_effects(pane_id);
            self.run_effects(effects);
        } else if close {
            self.close_pane(pane_id);
        }
        cx.notify();
    }

    /// The "Editor" entry of the new-pane menu: the editor place of the selected workspace, as
    /// the rail's Editor opens it. The tab that shows takes the keyboard; a workspace with no
    /// file open shows the project panel to pick one from.
    pub(crate) fn open_editor_place(&mut self, cx: &mut Context<Self>) {
        self.close_menu(cx);
        if let Some(workspace_id) = self.state.selected_workspace_id() {
            let effects = self.state.editor_place(&workspace_id);
            self.select_destination(Destination::Editor, cx);
            self.run_effects(effects);
        }
        cx.notify();
    }

    pub(crate) fn new_terminal(&mut self, _: &NewTerminal, _: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_is_modal() {
            return;
        }
        self.open_pane(None, cx);
    }

    /// Opens a terminal, or an agent running `harness`, in the selected workspace.
    pub(crate) fn open_pane(&mut self, harness: Option<String>, cx: &mut Context<Self>) {
        if let Some((workspace_id, ticket)) = self.pane_ticket() {
            self.state.expect_open(ticket, &workspace_id);
            self.request_pane(workspace_id, harness, None, ticket, cx);
        }
    }

    /// Opens a terminal that runs `harness` in the selected workspace; nothing while the harness
    /// cannot start one.
    pub(crate) fn open_terminal_running(&mut self, harness: String, cx: &mut Context<Self>) {
        if let Some((workspace_id, ticket)) = self.pane_ticket()
            && let Some(command) =
                self.state
                    .open_harness_terminal_request(workspace_id.clone(), harness, ticket)
        {
            self.state.expect_open(ticket, &workspace_id);
            self.send_open(command, ticket, cx);
        }
    }

    /// The selected workspace and a ticket for a pane asked for in it.
    fn pane_ticket(&mut self) -> Option<(String, u64)> {
        let workspace_id = self.state.selected_workspace()?.workspace_id.clone();
        Some((workspace_id, self.next_ticket()))
    }

    pub(crate) fn next_ticket(&mut self) -> u64 {
        self.next_ticket += 1;
        self.next_ticket
    }

    /// Asks the engine to open the pane that request `ticket` waits for. A request the queue
    /// refuses releases it at once.
    pub(crate) fn request_pane(
        &mut self,
        workspace_id: String,
        harness: Option<String>,
        cwd: Option<String>,
        ticket: u64,
        cx: &mut Context<Self>,
    ) {
        let command = self
            .state
            .open_pane_request(workspace_id, harness, cwd, ticket);
        self.send_open(command, ticket, cx);
    }

    /// Sends the command that opens the pane `ticket` waits for. A queue that refuses it releases
    /// the ticket at once.
    pub(crate) fn send_open(&mut self, command: Command, ticket: u64, cx: &mut Context<Self>) {
        if self.send(command) {
            // The new pane lands among the others, which are shown again (ADR 0184).
            self.stage.zoom.leave();
            self.close_menu(cx);
        } else {
            // As when the engine refuses it: a form that waits for the ticket is told too.
            self.apply(vec![Event::OpenFailed { ticket }], cx);
        }
        cx.notify();
    }
}
