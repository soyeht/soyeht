//! An engine handle as the carrier of a move reads it (contract 26, section 10.1): the requests of
//! the connection that is up, and the durable `move.updated` events it has received.

use super::{Engine, Shared};
use crate::{Error, Result, attachments::Upload, r#move::Machine};
use serde_json::Value;
use soyeht_protocol::{MoveManifest, MoveUpdatedEvent, Request};
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

/// What an engine says of itself, kept when its connection drops.
pub(super) struct Said {
    /// What its machine is called, when its `welcome` names it.
    pub(super) machine: Option<String>,
    /// What its snapshot offers.
    pub(super) capabilities: Vec<Value>,
}

impl Shared {
    pub(super) fn heard(&self, said: Option<Said>) {
        *self.said.lock().unwrap_or_else(PoisonError::into_inner) = said;
    }

    /// `read` of what the engine said, when it has.
    fn said<T>(&self, read: impl FnOnce(&Said) -> T) -> Option<T> {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(read)
    }
}

impl Engine {
    /// What the engine's machine is called, when it has said.
    pub(crate) fn machine_name(&self) -> Option<String> {
        self.shared.said(|said| said.machine.clone()).flatten()
    }

    /// The person accepted another engine here: what the old one said is not its word.
    pub(crate) fn forget_said(&self) {
        self.shared.heard(None);
    }

    /// Has the engine say what a recorded state says of it, for a window that replays one.
    pub(crate) fn replay_said(&self, machine: &str, capabilities: Vec<Value>) {
        self.shared.heard(Some(Said {
            machine: Some(machine.to_owned()),
            capabilities,
        }));
    }
}

/// One engine for the carrier. It holds the handle, not a connection: each call goes over the
/// connection that is up at that moment, and fails with `Error::Disconnected` when none is, which
/// the carrier waits out. So the same `Wire` serves a move across the reconnects of its engine.
#[derive(Clone)]
pub struct Wire {
    shared: Arc<Shared>,
}

impl Wire {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }

    fn rpc(&self) -> Result<Arc<crate::rpc::Rpc>> {
        self.shared.rpc().ok_or(Error::Disconnected)
    }
}

impl Machine for Wire {
    fn call(&self, request: &Request) -> Result<Value> {
        self.rpc()?.call(request)
    }

    fn upload(&self, request: &Request, upload: &Upload) -> Result<Value> {
        self.rpc()?
            .call_with_uploads(request, std::slice::from_ref(upload))
    }

    fn download(&self, request: &Request) -> Result<(Value, Vec<u8>)> {
        self.rpc()?.call_download(request)
    }

    fn capabilities(&self) -> Option<Vec<Value>> {
        self.shared.said(|said| said.capabilities.clone())
    }

    fn next_update(&self, move_id: &str, within: Duration) -> Option<MoveUpdatedEvent> {
        self.shared.moves.next(move_id, within)
    }

    fn prepared_manifest(&self, move_id: &str) -> Option<MoveManifest> {
        self.shared.moves.manifest(move_id)
    }
}
