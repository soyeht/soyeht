//! The queues of the engine handle, one for each [`commands::Lane`], and the workers that serve
//! them.

use super::{Shared, work};
use crate::{
    Result,
    commands::{self, Command},
    session::EventSink,
};
use std::sync::{Arc, mpsc};

/// Commands waiting for the worker. Keystrokes are merged, so reaching this means the engine
/// has stopped answering.
const COMMAND_QUEUE: usize = 1024;

pub(super) struct Queues {
    commands: mpsc::SyncSender<Command>,
    /// Fetches wait in a queue of their own, served by a second worker, and folder listings in
    /// another, served by a third ([`commands::Lane`]).
    fetches: mpsc::SyncSender<Command>,
    listings: mpsc::SyncSender<Command>,
}

impl Queues {
    /// The three queues, each with its worker.
    pub(super) fn start(shared: &Arc<Shared>, events: &EventSink) -> Self {
        let (commands, queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (fetches, fetch_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (listings, listing_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        // One worker for what the person does, one for fetching: a transcript per pane, usage and
        // the harness list queue up at every connection and must not delay a keystroke. One for
        // folder listings, which must not delay a fetch.
        for queue in [queue, fetch_queue, listing_queue] {
            let (shared, events) = (Arc::clone(shared), events.clone());
            std::thread::spawn(move || work(&queue, &events, &shared));
        }
        Self {
            commands,
            fetches,
            listings,
        }
    }

    /// Puts `command` in the queue of its lane, after its wait when it has one. Never blocks:
    /// when the queue is full the command is refused.
    pub(super) fn send(&self, command: Command) -> Result<()> {
        let queue = match command.lane() {
            commands::Lane::Commands => &self.commands,
            commands::Lane::Fetches => &self.fetches,
            commands::Lane::Listings => &self.listings,
        };
        if let Some(wait) = command.delay() {
            let queue = queue.clone();
            std::thread::spawn(move || {
                std::thread::sleep(wait);
                // The worker is gone only when the application quits.
                if queue.send(command).is_err() {
                    soyeht_platform::log::event("desktop.delayed_command_dropped", &[]);
                }
            });
            return Ok(());
        }
        Ok(queue.try_send(command)?)
    }
}
