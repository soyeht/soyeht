//! Revoking this computer's own device on a paired machine (contract 22, section 5).
//!
//! The engine answers the revocation and then closes the device's connection. An engine that
//! closes it before the answer is queued leaves the device with nothing to read, and the device
//! cannot tell that from a connection that was lost. So an end that came after the request was
//! written is checked by dialling once more: an engine that refuses this device's `hello` as
//! `unauthorized` has revoked it.

use crate::{
    Error, Result,
    device::{self, Credential},
    engine::{CLIENT_NAME, Engine},
    r#move::Inbox,
    session::Session,
};
use soyeht_protocol::{DeviceRevokeParams, ErrorKind, Request, client_policy};
use std::{sync::Arc, time::Duration};

/// The most new connections made after the first request ended with no answer. The first one
/// either is refused as `unauthorized` (the revocation was done) or asks again; if that request
/// also ends with no answer, the second one is the check.
const REDIALS: usize = 2;

/// Whether this computer's device is no longer on the paired machine `credential` names. Only a
/// genuine failure says it is: an engine that cannot be reached, or that answered with an error
/// other than `unauthorized`, which means the access is gone already.
pub(super) fn own_device(engine: Option<&Engine>, credential: &Credential) -> bool {
    let request = Request::DeviceRevoke(DeviceRevokeParams {
        device_id: credential.device_id().to_owned(),
        idempotency_key: uuid::Uuid::new_v4().to_string(),
    });
    let deadline = Duration::from_millis(client_policy::MACHINE_PROBE_MS);
    let first = match engine {
        Some(engine) => engine.ask(&request, deadline),
        None => Err(Error::Disconnected),
    };
    if let Some(done) = settled(&first) {
        return done;
    }
    for _ in 0..REDIALS {
        match redial(credential, &request, deadline) {
            Attempt::Done => return true,
            Attempt::Failed => return false,
            Attempt::Ended => {}
        }
    }
    false
}

/// What a request's end says: revoked, not revoked, or nothing (the connection ended).
fn settled(answer: &Result<serde_json::Value>) -> Option<bool> {
    let Err(error) = answer else {
        return Some(true);
    };
    match error {
        // An answer that is an error is the engine's own word: only "unauthorized" says the access
        // is gone already, and every other error leaves the device listed there.
        Error::Remote(refusal) => Some(refusal.data.kind == ErrorKind::Unauthorized),
        // The connection ended, or never was: nothing is said either way.
        _ => None,
    }
}

#[derive(PartialEq, Eq)]
enum Attempt {
    Done,
    /// The engine answered, or could not be reached: the device stays listed.
    Failed,
    /// The connection ended after the request was written: the next dial tells.
    Ended,
}

/// One new connection with the device's own access: a refused `hello` is the revocation done, and
/// a connection that is made asks again.
fn redial(credential: &Credential, request: &Request, deadline: Duration) -> Attempt {
    let Ok(link) = credential.socket_address().and_then(device::connect) else {
        return Attempt::Failed;
    };
    // The events of this connection are of no use to anyone, and no move is carried over it.
    let (events, _unused) = async_channel::unbounded();
    let Ok(session) = Session::open(link, events, None, Arc::new(Inbox::default())) else {
        return Attempt::Failed;
    };
    let attempt = match session.handshake_device(CLIENT_NAME, credential) {
        Ok(_) => match settled(&session.rpc.call_within(request, deadline)) {
            Some(true) => Attempt::Done,
            Some(false) => Attempt::Failed,
            None => Attempt::Ended,
        },
        Err(error) => match settled(&Err(error)) {
            Some(true) => Attempt::Done,
            _ => Attempt::Failed,
        },
    };
    session.rpc.close();
    attempt
}
