//! What `events.subscribe` owes an app that was away: the events since its cursor, a page at a
//! time.
//!
//! Each page is read under the Core lock and written at the pace of the reader, as the pages of
//! `state.snapshot` are, so a long absence neither holds the lock for thousands of rows nor closes
//! a healthy connection as a slow one. Live events begin in the lock hold that finds nothing left
//! to replay, so every event arrives once and in order.

use crate::{
    commit_marks::Mark,
    core::Core,
    core_lock::{self, Shared},
    dispatch::Outcome,
    errors::{self, Result},
    model,
    outbox::Outbox,
};
use serde_json::{Value, json};
use soyeht_protocol::{frame::Frame, method};
use soyeht_store::database::Event;
use uuid::Uuid;

/// Events read in one hold of the Core lock.
pub(super) const EVENT_REPLAY_PAGE: usize = 128;

/// Answers a short absence at once, and leaves a longer one to [`resolve`].
pub(crate) fn subscribe(
    core: &mut Core,
    connection: &str,
    request_id: Value,
    params: &Value,
) -> Result<Outcome> {
    let since = params["since"]
        .as_str()
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| errors::invalid("Invalid event cursor"))?;
    let (through, events) = core
        .store
        .replay_page(since, EVENT_REPLAY_PAGE)
        .map_err(errors::storage)?;
    let subscription_id = Uuid::new_v4().to_string();
    let client = errors::invariant(
        core.clients.get_mut(connection),
        "Subscription connection disappeared",
    )?;
    if events.len() < EVENT_REPLAY_PAGE {
        let mut frames = Vec::with_capacity(events.len());
        for event in &events {
            frames.push(model::notification(&event.method, event.params.clone())?);
        }
        let bytes: usize = frames.iter().map(json_bytes).sum();
        // With no event to send there is nothing to wait for, and no page to go on from.
        if events.is_empty() || client.outbox.has_room_for(bytes, crate::replay::ROOM_LEVEL) {
            for frame in frames {
                client.outbox.send(frame);
            }
            go_live(core, connection, request_id, &subscription_id, through)?;
            return Ok(Outcome::Queued);
        }
    }
    // A connection that subscribes again gets no live event between the pages.
    client.events = false;
    Ok(Outcome::EventReplay {
        first: events,
        subscription_id,
    })
}

fn json_bytes(frame: &Frame) -> usize {
    match frame {
        Frame::Json(bytes) => bytes.len(),
        Frame::Terminal { .. } | Frame::Attachment { .. } => 0,
    }
}

/// Turns live events on and queues the answer in one hold of the lock, so that no live event
/// overtakes it.
fn go_live(
    core: &mut Core,
    connection: &str,
    request_id: Value,
    subscription_id: &str,
    through: u64,
) -> Result<()> {
    let reply = model::response(
        method::EVENTS_SUBSCRIBE,
        request_id,
        json!({"subscriptionId": subscription_id, "through": through.to_string()}),
    )?;
    let mark = core.marks().now();
    let client = errors::invariant(
        core.clients.get_mut(connection),
        "Subscription connection disappeared",
    )?;
    client.events = true;
    if client
        .outbox
        .send_answer(reply, method::EVENTS_SUBSCRIBE, mark)
    {
        Ok(())
    } else {
        Err(errors::Error::ConnectionClosed)
    }
}

/// Sends the pages an [`Outcome::EventReplay`] stands for. Any other outcome passes unchanged.
pub(super) async fn resolve(
    core: &Shared,
    connection: &str,
    outbox: &Outbox,
    request_id: &Value,
    outcome: Result<Outcome>,
    mark: Mark,
) -> (Result<Outcome>, Mark) {
    match outcome {
        Ok(Outcome::EventReplay {
            first,
            subscription_id,
        }) => {
            let request = (connection, request_id, subscription_id.as_str());
            let sent = send_pages(core, request, outbox, first, mark).await;
            (sent.map(|()| Outcome::Queued), mark)
        }
        other => (other, mark),
    }
}

async fn send_pages(
    core: &Shared,
    (connection, request_id, subscription_id): (&str, &Value, &str),
    outbox: &Outbox,
    mut page: Vec<Event>,
    mut mark: Mark,
) -> Result<()> {
    loop {
        let last = page.last().map_or(0, |event| event.id);
        for event in page {
            outbox
                .write_page(model::notification(&event.method, event.params)?, mark)
                .await?;
        }
        let connection = connection.to_owned();
        let request_id = request_id.clone();
        let subscription_id = subscription_id.to_owned();
        let (next, read_at) = core_lock::with_mark(core, "events_replay", move |state| {
            state.open_client(&connection)?;
            let (through, events) = state
                .store
                .replay_page(last, EVENT_REPLAY_PAGE)
                .map_err(errors::storage)?;
            if events.is_empty() {
                go_live(state, &connection, request_id, &subscription_id, through)?;
            }
            Ok(events)
        })
        .await;
        page = next?;
        mark = read_at;
        if page.is_empty() {
            return Ok(());
        }
    }
}
