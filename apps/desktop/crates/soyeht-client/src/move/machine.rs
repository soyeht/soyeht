//! What the carrier needs of an engine, and of the clock.

use crate::{Error, Result, attachments::Upload};
use serde_json::Value;
use soyeht_protocol::{
    EngineCapability, EventName, MoveManifest, MoveState, MoveUpdatedEvent, Request,
};
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// One engine, as the client holds it: a connection that answers requests, and the durable
/// `move.updated` events it has pushed (contract 22). Every method may fail with a lost connection
/// (`Error::Disconnected`, `Error::Timeout`), which the carrier waits out and tries again.
pub trait Machine: Sync {
    /// Sends the request and waits for its result.
    fn call(&self, request: &Request) -> Result<Value>;
    /// As `call`, for a request that names attachments (`move.part.put`).
    fn upload(&self, request: &Request, upload: &Upload) -> Result<Value>;
    /// As `call`, for a request whose answer carries an attachment (`move.part.get`).
    fn download(&self, request: &Request) -> Result<(Value, Vec<u8>)>;
    /// The `capabilities` of the engine, as its snapshot lists them.
    fn capabilities(&self) -> Vec<Value>;
    /// The next `move.updated` of `move_id` this connection has received and the carrier has not
    /// read, waiting up to `within`.
    fn next_update(&self, move_id: &str, within: Duration) -> Option<MoveUpdatedEvent>;
    /// The manifest of the last `prepared` this connection saw for `move_id`: what a carrier that
    /// takes up a move needs to send it, until `move.status` holds it (slice M4).
    fn prepared_manifest(&self, move_id: &str) -> Option<MoveManifest>;
}

/// An engine that no request reaches: every call fails with a lost connection, and it says which
/// capabilities it offers. A replay of the window and the tests of the rules that only ask what an
/// engine offers use it where no engine moves anything.
pub struct Unreached(pub Vec<Value>);

impl Machine for Unreached {
    fn call(&self, _: &Request) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn upload(&self, _: &Request, _: &Upload) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn download(&self, _: &Request) -> Result<(Value, Vec<u8>)> {
        Err(Error::Disconnected)
    }
    fn capabilities(&self) -> Vec<Value> {
        self.0.clone()
    }
    fn next_update(&self, _: &str, _: Duration) -> Option<MoveUpdatedEvent> {
        None
    }
    fn prepared_manifest(&self, _: &str) -> Option<MoveManifest> {
        None
    }
}

/// Whether the engine offers `session-move` (contract 26, section 9.1).
pub fn offers_session_move(machine: &dyn Machine) -> bool {
    crate::snapshot::offers(&machine.capabilities(), EngineCapability::SessionMove)
}

/// The time the carrier tells and waits by.
pub trait Time: Sync {
    /// Milliseconds on a clock that only moves forward.
    fn now_ms(&self) -> u64;
    /// Waits.
    fn pause(&self, duration: Duration);
    /// A new `moveId`, which names the move on both engines.
    fn new_id(&self) -> String;
}

/// The system's time: the clock of the process, real waits, and a random `moveId`.
#[derive(Default)]
pub struct Wall;

impl Time for Wall {
    fn now_ms(&self) -> u64 {
        static START: OnceLock<Instant> = OnceLock::new();
        let elapsed = START.get_or_init(Instant::now).elapsed();
        u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
    }

    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn new_id(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

/// The most updates an [`Inbox`] holds before it drops the oldest: a move produces a handful.
const HELD_UPDATES: usize = 64;
/// The most manifests it keeps: one for each move the engines can have open at once, and some more.
const HELD_MANIFESTS: usize = 8;

/// The `move.updated` events a connection received, for [`Machine::next_update`] and
/// [`Machine::prepared_manifest`] to answer from. The connection feeds it from the notifications it
/// already routes.
#[derive(Default)]
pub struct Inbox {
    held: Mutex<Held>,
    arrived: Condvar,
}

#[derive(Default)]
struct Held {
    unread: VecDeque<MoveUpdatedEvent>,
    manifests: Vec<(String, MoveManifest)>,
}

impl Inbox {
    /// Keeps `params` when `name` is `move.updated` and they read as one.
    pub fn accept(&self, name: EventName, params: &Value) {
        if name != EventName::MoveUpdated {
            return;
        }
        // An event this build cannot read is not one it can act on; the carrier asks the engine.
        let Ok(update) = serde_json::from_value::<MoveUpdatedEvent>(params.clone()) else {
            return;
        };
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if update.state == MoveState::Prepared
            && let Some(manifest) = &update.manifest
        {
            held.manifests.retain(|(id, _)| *id != update.move_id);
            held.manifests
                .push((update.move_id.clone(), manifest.clone()));
            if held.manifests.len() > HELD_MANIFESTS {
                held.manifests.remove(0);
            }
        }
        held.unread.push_back(update);
        while held.unread.len() > HELD_UPDATES {
            held.unread.pop_front();
        }
        self.arrived.notify_all();
    }

    /// The oldest unread update of `move_id`, waiting up to `within` for one.
    pub fn next(&self, move_id: &str, within: Duration) -> Option<MoveUpdatedEvent> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut held, _) = self
            .arrived
            .wait_timeout_while(held, within, |held| {
                !held.unread.iter().any(|update| update.move_id == move_id)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let at = held
            .unread
            .iter()
            .position(|update| update.move_id == move_id)?;
        held.unread.remove(at)
    }

    /// The manifest of the last `prepared` seen for `move_id`.
    pub fn manifest(&self, move_id: &str) -> Option<MoveManifest> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.manifests
            .iter()
            .find(|(id, _)| id == move_id)
            .map(|(_, manifest)| manifest.clone())
    }
}
