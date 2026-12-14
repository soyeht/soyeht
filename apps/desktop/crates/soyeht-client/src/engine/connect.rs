//! Opening and serving one connection of an engine handle, by the route its target names.

use super::{Shared, connection_opened};
use crate::{
    Error,
    device::{self, Credential},
    event::Event,
    machines::{self, Reason, RouteEnd, Ssh},
    session::{EventSink, Session},
    transport::{self, Link},
    web_host::Host,
};
use soyeht_protocol::ErrorKind;
use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

/// Where the connection goes: the engine on this computer, the one a paired device dials, or the
/// one a machine's own `ssh` reaches (contract 22).
pub(super) enum Target {
    Local(PathBuf),
    Device(Credential),
    Ssh {
        program: PathBuf,
        target: machines::Target,
    },
}

impl Target {
    /// Only the engine of this computer may use the window's browser (contract 22, section 7).
    pub(super) fn is_local(&self) -> bool {
        matches!(self, Self::Local(_))
    }
}

/// How a connection ended, and for the `ssh` route the reason of it.
pub(super) struct Ended {
    pub(super) error: Error,
    pub(super) route: Option<RouteEnd>,
}

impl From<Error> for Ended {
    fn from(error: Error) -> Self {
        Self { error, route: None }
    }
}

/// Connects, hands the application its state, and returns why the connection ended.
pub(super) fn run_connection(
    target: &Target,
    client: &str,
    events: &EventSink,
    shared: &Shared,
) -> Ended {
    let (link, ssh) = match open(target) {
        Ok(opened) => opened,
        Err(ended) => return ended,
    };
    connection_opened(shared);
    // The role is claimed unless the engine refused it to the last connection, and the claim is
    // tried again once that connection is over: the window that held the role may have gone. Only
    // the engine of this computer is offered the window's browser, never another machine's.
    let host = shared
        .host
        .clone()
        .filter(|_| target.is_local())
        .filter(|_| !shared.host_refused.swap(false, Ordering::Relaxed));
    let error = serve(target, link, client, events, shared, host);
    // The `ssh` of the route ends with the route.
    drop(ssh);
    let route = matches!(target, Target::Ssh { .. }).then(|| RouteEnd {
        reason: route_reason(&error),
        kind: None,
    });
    Ended { error, route }
}

/// How a route that was up ended: lost, or refused for its version.
fn route_reason(error: &Error) -> Reason {
    let version = match error {
        Error::Protocol(error) => {
            matches!(error, soyeht_protocol::Error::UnsupportedProtocolVersion)
        }
        Error::Remote(refusal) => refusal.data.kind == ErrorKind::ProtocolVersionUnsupported,
        _ => false,
    };
    if version {
        Reason::Version
    } else {
        Reason::Ended
    }
}

/// The stream to the engine the target names. An `ssh` that was started comes with it.
fn open(target: &Target) -> std::result::Result<(Link, Option<Ssh>), Ended> {
    let link = match target {
        Target::Local(socket) => transport::connect(socket),
        Target::Device(credential) => credential.socket_address().and_then(device::connect),
        Target::Ssh { program, target } => {
            return machines::connect(program, target)
                .map(|(link, ssh)| (link, Some(ssh)))
                .map_err(|end| Ended {
                    error: Error::Disconnected,
                    route: Some(end),
                });
        }
    };
    link.map(|link| (link, None)).map_err(Ended::from)
}

fn serve(
    target: &Target,
    link: Link,
    client: &str,
    events: &EventSink,
    shared: &Shared,
    host: Option<Arc<Host>>,
) -> Error {
    let session = match Session::open(link, events.clone(), host) {
        Ok(session) => session,
        Err(error) => return error,
    };
    let handshake = match target {
        Target::Local(_) | Target::Ssh { .. } => session.handshake(client),
        Target::Device(credential) => session.handshake_device(client, credential),
    };
    let started = handshake.and_then(|snapshot| {
        shared.set(Some(Arc::clone(&session.rpc)));
        let since = snapshot.cursor;
        events
            .send_blocking(Event::Connected(snapshot))
            .map_err(|_| Error::Disconnected)?;
        session.subscribe_events(since)
    });
    match started {
        Ok(()) => session.wait(),
        Err(error) => {
            session.rpc.close();
            let reader = session.wait();
            if matches!(&error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::WebHostUnavailable)
            {
                shared.host_refused.store(true, Ordering::Relaxed);
            }
            // A handshake cut short by the connection ending is explained by how it ended.
            if matches!(error, Error::Disconnected) {
                reader
            } else {
                error
            }
        }
    }
}
