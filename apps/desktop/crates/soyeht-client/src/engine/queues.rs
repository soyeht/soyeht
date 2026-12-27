//! The queues of the engine handle, one for each [`commands::Lane`], and the workers that serve
//! them.

use super::{Shared, report, work};
use crate::{
    Error, Result,
    commands::{self, Command},
    input_send::PaneInputs,
    session::EventSink,
};
use soyeht_protocol::PaneInputResult;
use std::sync::{Arc, atomic::Ordering, mpsc};

/// Commands waiting for the worker. Keystrokes are merged, so reaching this means the engine
/// has stopped answering.
const COMMAND_QUEUE: usize = 1024;

pub(super) struct Queues {
    shared: Arc<Shared>,
    events: EventSink,
    /// Typing has its own lane and worker so a keystroke never waits behind any other command.
    input: mpsc::SyncSender<Command>,
    commands: mpsc::SyncSender<Command>,
    /// Subscriptions, fetches and folder listings wait in queues of their own, each served by its
    /// own worker ([`commands::Lane`]).
    streams: mpsc::SyncSender<Command>,
    fetches: mpsc::SyncSender<Command>,
    listings: mpsc::SyncSender<Command>,
}

impl Queues {
    /// The queues, each with its worker.
    pub(super) fn start(shared: &Arc<Shared>, events: &EventSink) -> Self {
        let (input, input_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (commands, queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (streams, stream_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (fetches, fetch_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (listings, listing_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        {
            let (shared, events) = (Arc::clone(shared), events.clone());
            std::thread::spawn(move || work_input(&input_queue, &events, &shared));
        }
        for queue in [queue, stream_queue, fetch_queue, listing_queue] {
            let (shared, events) = (Arc::clone(shared), events.clone());
            std::thread::spawn(move || work(&queue, &events, &shared));
        }
        Self {
            shared: Arc::clone(shared),
            events: events.clone(),
            input,
            commands,
            streams,
            fetches,
            listings,
        }
    }

    /// Puts `command` in the queue of its lane, after its wait when it has one. Never blocks:
    /// when the queue is full the command is refused.
    pub(super) fn send(&self, command: Command) -> Result<()> {
        if let Some(ticket) = command.ticket() {
            self.shared.last_ticket.fetch_max(ticket, Ordering::AcqRel);
        }
        let queue = match command.lane() {
            commands::Lane::Input => &self.input,
            commands::Lane::Commands => &self.commands,
            commands::Lane::Streams => &self.streams,
            commands::Lane::Fetches => &self.fetches,
            commands::Lane::Listings => &self.listings,
        };
        if let Some(wait) = command.delay() {
            let (queue, events) = (queue.clone(), self.events.clone());
            std::thread::spawn(move || {
                std::thread::sleep(wait);
                deliver_delayed(&queue, &events, command);
            });
            return Ok(());
        }
        let closed = match &command {
            Command::ClosePane { .. } => Some(command.clone()),
            _ => None,
        };
        queue.try_send(command)?;
        // The sender of the pane's typing ends with the pane, and only once the close is on its way.
        if let Some(close) = closed {
            // ignored: with a full input queue, the engine's refusal or the idle prune ends it.
            let _ = self.input.try_send(close);
        }
        Ok(())
    }
}

/// Sends a command after its wait, on a thread of its own. One that a full queue refuses is told
/// as failed, so that an editor write is tried again.
fn deliver_delayed(queue: &mpsc::SyncSender<Command>, events: &EventSink, command: Command) {
    match queue.try_send(command) {
        Ok(()) => {}
        Err(mpsc::TrySendError::Full(command)) => {
            soyeht_platform::log::event("desktop.delayed_command_dropped", &[]);
            if let Some(event) = command.failure(&Error::Busy) {
                // ignored: the window is gone.
                let _ = events.send_blocking(event);
            }
        }
        Err(mpsc::TrySendError::Disconnected(_)) => {
            soyeht_platform::log::event("desktop.delayed_command_dropped", &[]);
        }
    }
}

/// The next input command, pruning the senders of panes that have gone quiet while it waits.
fn next_input(queue: &mpsc::Receiver<Command>, inputs: &mut PaneInputs) -> Option<Command> {
    loop {
        let Some(wait) = inputs.next_prune() else {
            // ignored: every sender is gone: the application is quitting.
            return queue.recv().ok();
        };
        match queue.recv_timeout(wait) {
            Ok(command) => return Some(command),
            Err(mpsc::RecvTimeoutError::Timeout) => inputs.prune_idle(),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn work_input(queue: &mpsc::Receiver<Command>, events: &EventSink, shared: &Arc<Shared>) {
    let mut carry = None;
    let mut inputs = pane_inputs(events, shared);
    loop {
        let next = match carry.take() {
            Some(command) => command,
            None => match next_input(queue, &mut inputs) {
                Some(command) => command,
                None => return,
            },
        };
        match commands::coalesce(next, queue, &mut carry) {
            Command::Input { pane_id, bytes } => {
                if let Err(error) = inputs.send(&pane_id, bytes)
                    && !report(events, &error)
                {
                    return;
                }
            }
            Command::ClosePane { pane_id } => inputs.close(&pane_id),
            _ => {}
        }
    }
}

/// The senders of the typing of each pane: each request goes to the engine on the connection the
/// application has when it is sent, retried with the same idempotency key on connection loss or
/// timeout (`input_send`).
fn pane_inputs(events: &EventSink, shared: &Arc<Shared>) -> PaneInputs {
    let for_deliver = Arc::clone(shared);
    let for_connected = Arc::clone(shared);
    let events = events.clone();
    PaneInputs::new(
        move |request| {
            let rpc = for_deliver.rpc().ok_or(Error::Disconnected)?;
            let result = rpc.call(request)?;
            let accepted = serde_json::from_value::<PaneInputResult>(result)?.accepted_bytes;
            Ok(usize::try_from(accepted).unwrap_or(usize::MAX))
        },
        move || for_connected.rpc().is_some_and(|rpc| !rpc.is_lost()),
        move |error| {
            // Nobody is left to tell when the application is gone.
            report(&events, error);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{EditorCommand, EditorEvent, Failure, Unsent},
        event::Event,
    };
    use std::time::Duration;

    #[test]
    fn engine_delayed_command_does_not_block_on_full_queue() {
        let (queue, _rx) = mpsc::sync_channel(1);
        let (events, inbox) = async_channel::bounded(4);
        queue
            .try_send(Command::Focus {
                pane_id: "t1".into(),
            })
            .unwrap();
        let [file_id, base, key] = ["f1", "1", "k"].map(str::to_owned);
        let write = Command::Editor(EditorCommand::Write {
            file_id,
            base,
            key,
            edits: Vec::new(),
            send: 7,
            writing: false,
            told: false,
            after: Duration::from_millis(10),
        });
        deliver_delayed(&queue, &events, write);
        assert!(matches!(
            inbox.try_recv(),
            Ok(Event::Editor(EditorEvent::Failed(Failure::Write {
                send: 7,
                why: Unsent::Late,
                ..
            })))
        ));
    }
}
