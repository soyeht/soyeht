//! Carrying out what the replica asks for, and telling the engine about a terminal's size.

use super::Workbench;
use crate::destination::Destination;
use gpui::Context;
use soyeht_client::{
    Command, Effect,
    screen::{
        TerminalScreen,
        settle::{Fit, SETTLE},
    },
    state::problem::kind,
};
use std::time::Instant;

impl Workbench {
    /// Carries out one thing the replica asks for.
    pub(crate) fn run_effect(&mut self, effect: Effect) {
        // What only asks the engine for something is the same in every application.
        let requests = effect.commands();
        if !requests.is_empty() {
            for command in requests {
                self.send_telling(command);
            }
            return;
        }
        match effect {
            Effect::Lost(paths) => self.state.report_lost(paths),
            Effect::Say(text) => self.state.report(kind::EDITOR_NOT_DONE, text),
            Effect::Resync => {
                if let Some(engine) = self.machines.engine() {
                    engine.resync();
                }
            }
            Effect::StoreLayout {
                workspace_id,
                layout,
            } => {
                // A queue that is full refuses it the way an engine does: the layout goes back.
                self.run_effect(Effect::Send(Command::SetLayout {
                    workspace_id,
                    layout,
                }));
            }
            // The pane the person opened takes the keyboard, as a new terminal does on the Mac.
            Effect::FocusPane(pane_id) => {
                // A pane the current place does not show is in the agents' place.
                if !self.destination.is_pane_grid()
                    || self
                        .state
                        .pane(&pane_id)
                        .is_some_and(|pane| !self.destination.shows(&pane.mode))
                {
                    self.destination = Destination::Agents;
                }
                self.state.show_pane(&pane_id);
                self.announce_focus();
                self.stage.reveal = Some(pane_id.clone());
                self.focus_request = Some(pane_id);
            }
            Effect::Send(command) => self.send_telling(command),
            // Answered above.
            _ => {}
        }
    }

    /// Queues a command. One the queue refuses never gets an answer: the replica is told, so that
    /// what waits for it is not stuck (a message goes back to its composer, a read that something
    /// follows is asked for again).
    pub(crate) fn send_telling(&mut self, command: Command) {
        let failure = command.failure(&soyeht_client::Error::Busy);
        if !self.send(command)
            && let Some(event) = failure
        {
            let effects = self.state.apply(event);
            self.run_effects(effects);
        }
    }

    /// Called while painting a terminal: fits its screen to the room it has, once the size has
    /// held for a moment (see `settle`), and tells the engine when the size really changed.
    pub fn fit_terminal(
        &mut self,
        pane_id: &str,
        (rows, cols): (u16, u16),
        cx: &mut Context<Self>,
    ) {
        if rows == 0 || cols == 0 {
            return;
        }
        if self.state.shown_screen(pane_id).is_none() {
            return;
        }
        // A view smaller than the least screen the parser holds asks for that screen, so it is
        // not offered again at every frame.
        let (rows, cols) = TerminalScreen::fitted(rows, cols);
        let announced = self.state.announced_size(pane_id);
        let settle = &mut self.panes.of(pane_id).terminal.settle;
        let step = match announced {
            Some(current) => settle.offer((rows, cols), current, Instant::now()),
            None => {
                settle.offer((rows, cols), (rows, cols), Instant::now());
                Fit::Now
            }
        };
        match step {
            Fit::Nothing => {}
            Fit::Wait { ask_again } => {
                if ask_again {
                    // Nothing is drawn again when the drag stops: a frame is asked for.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SETTLE).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            // The window closed meanwhile; there is nothing to draw.
                        }
                    })
                    .detach();
                }
            }
            Fit::Now => {
                if let Some((rows, cols)) = self.state.fit_terminal(pane_id, rows, cols) {
                    self.send(Command::Resize {
                        pane_id: pane_id.to_owned(),
                        rows,
                        cols,
                    });
                }
            }
        }
    }
}
