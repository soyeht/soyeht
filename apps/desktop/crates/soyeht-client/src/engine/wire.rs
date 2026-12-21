//! An engine handle as the carrier of a move reads it (contract 26, section 10.1): the requests of
//! the connection that is up, and the durable `move.updated` events it has received.

use super::Shared;
use crate::{Error, Result, attachments::Upload, r#move::Machine};
use serde_json::Value;
use soyeht_protocol::{MoveManifest, MoveUpdatedEvent, Request};
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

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

    fn capabilities(&self) -> Vec<Value> {
        self.shared
            .capabilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn next_update(&self, move_id: &str, within: Duration) -> Option<MoveUpdatedEvent> {
        self.shared.moves.next(move_id, within)
    }

    fn prepared_manifest(&self, move_id: &str) -> Option<MoveManifest> {
        self.shared.moves.manifest(move_id)
    }
}
