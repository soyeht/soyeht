//! The sizes a terminal's output was written at (ADR 0224): asked of the supervisor with each change
//! of size, kept with the pane's screen, and told to the clients that follow the stream.

use crate::{
    errors::{self, Result},
    model::{self, Connected, RunningPane, StoredPane},
    supervisor_handle::Resized,
};
use soyeht_protocol::{StreamResizedEvent, StreamSize, event, frame::Frame};
use soyeht_ptyd::wire::{Request, Spawn};
use soyeht_store::segments::Size;
use std::{collections::BTreeMap, sync::Arc};

/// `size` as a client reads it.
pub(crate) fn on_the_wire(size: Size) -> StreamSize {
    StreamSize {
        from_offset: size.from.to_string(),
        cols: size.cols.into(),
        rows: size.rows.into(),
    }
}

/// What gives the process of `saved` the size of its pane, and asks from where its output has it.
/// None without a process.
pub(crate) fn resize_request(saved: &StoredPane, running: &RunningPane) -> Option<Request> {
    let read = running.screen.next_offset();
    Some(Request::Resize {
        instance_id: saved.instance_id.clone()?,
        cols: saved.pane.cols as u16,
        rows: saved.pane.rows as u16,
        read_through: Some(read.saturating_sub(saved.sequence_base)),
    })
}

/// The panes whose screens keep the sizes, and the clients that are told of them.
pub(crate) struct TerminalSizes<'a> {
    pub(crate) panes: &'a mut BTreeMap<String, RunningPane>,
    pub(crate) clients: &'a BTreeMap<String, Connected>,
}

impl TerminalSizes<'_> {
    /// Notes the size the process of pane `id` was started at. What a process wrote before the
    /// engine knew of its sizes is of no known size.
    pub(crate) fn note_start(&mut self, id: &str, saved: &StoredPane, spawn: &Spawn) {
        let from = saved.sequence_base;
        let unread = |running: &RunningPane| running.screen.next_offset() == from;
        if self.panes.get(id).is_some_and(unread) {
            let (cols, rows) = (spawn.cols, spawn.rows);
            self.note(id, Size { from, cols, rows });
        }
    }

    /// Notes the sizes the supervisor gave to terminals. Returns the panes that have a new one.
    pub(crate) fn note_taken(&mut self, sizes: Vec<Resized>) -> Vec<String> {
        let mut changed = Vec::new();
        for resized in sizes {
            let taken = self.panes.iter().find(|(_, running)| {
                running.stored.instance_id.as_ref() == Some(&resized.instance_id)
            });
            // The pane closed or has another process since.
            let Some((id, running)) = taken else {
                continue;
            };
            let id = id.clone();
            let size = Size {
                from: running
                    .stored
                    .sequence_base
                    .saturating_add(resized.from_seq),
                cols: resized.cols,
                rows: resized.rows,
            };
            if self.note(&id, size) {
                changed.push(id);
            }
        }
        changed
    }

    fn note(&mut self, id: &str, size: Size) -> bool {
        let running = self.panes.get_mut(id);
        let changed = running.is_some_and(|running| running.screen.note_size(size));
        if changed {
            errors::log_if_failed("engine.terminal_size_not_told", self.tell(id, size));
        }
        changed
    }

    fn tell(&self, id: &str, size: Size) -> Result<()> {
        for client in self.clients.values() {
            let Some(subscription) = client.streams.get(id) else {
                continue;
            };
            let resized = StreamResizedEvent {
                stream_id: subscription.stream_id.clone(),
                generation: subscription.generation,
                size: on_the_wire(size),
            };
            let notice: Frame =
                model::notification(event::STREAM_RESIZED, model::to_value(&resized)?)?;
            client
                .outbox
                .send_stream(notice, Arc::clone(&subscription.current));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
