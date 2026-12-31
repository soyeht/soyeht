//! Opening and serving one connection of an engine handle, by the route its target names.

use super::{Shared, supervise::connection_opened, wire::Said};
use crate::{
    Error,
    device::{self, Credential},
    event::Event,
    machines::{self, Admission, Held, Reason, RouteEnd, Ssh},
    session::{EventSink, Session},
    transport::{self, Link},
    web_host::Host,
};
use soyeht_protocol::{EngineCapability, ErrorKind};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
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

/// How a connection ended, and for a route to another machine the reason of it.
pub(super) struct Ended {
    pub(super) error: Error,
    pub(super) route: Option<RouteEnd>,
    /// The connection was closed before the client said anything but what it says first, because
    /// of which engine answered (or because the set of machines held it). The person decides.
    pub(super) held: Option<Held>,
    /// How long the connection stayed up after `events.subscribe` succeeded; none when it did not.
    pub(super) held_for: Option<Duration>,
}

impl From<Error> for Ended {
    fn from(error: Error) -> Self {
        Self {
            error,
            route: None,
            held: None,
            held_for: None,
        }
    }
}

/// Connects, hands the application its state, and returns why the connection ended.
pub(super) fn run_connection(
    target: &Target,
    client: &str,
    events: &EventSink,
    shared: &Shared,
) -> Ended {
    // A hold that came while no connection was up refuses the next one before it opens.
    if let Some(held) = shared.take_hold() {
        return Ended {
            held: Some(held),
            ..Ended::from(Error::Disconnected)
        };
    }
    let (link, ssh) = match open(target, &shared.stopped) {
        Ok(opened) => opened,
        Err(ended) => return *ended,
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
    let (error, admission, held_for) = serve(target, link, client, events, shared, host);
    // The `ssh` of the route ends with the route, and nobody waits for that end to close it.
    shared.disarm();
    drop(ssh);
    let route = match target {
        Target::Ssh { .. } => Some(route_reason(&error)),
        Target::Device(_) => Some(machines::paired_reason(&error)),
        Target::Local(_) => None,
    }
    .map(|reason| RouteEnd { reason, kind: None });
    // A hold the set of machines put on this connection while it was up ends it the same way.
    let held = admission.or_else(|| shared.take_hold());
    Ended {
        error,
        route,
        held,
        held_for,
    }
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
fn open(
    target: &Target,
    stop: &Arc<AtomicBool>,
) -> std::result::Result<(Link, Option<Ssh>), Box<Ended>> {
    let link = match target {
        Target::Local(socket) => transport::connect(socket),
        Target::Device(credential) => credential.socket_address().and_then(device::connect),
        Target::Ssh { program, target } => {
            return machines::connect(program, target, stop)
                .map(|(link, ssh)| (link, Some(ssh)))
                .map_err(|end| {
                    Box::new(Ended {
                        route: Some(end),
                        ..Ended::from(Error::Disconnected)
                    })
                });
        }
    };
    link.map(|link| (link, None)).map_err(|error| {
        let route = match target {
            // The engine could not be reached: this computer's own tailnet may be what is missing.
            Target::Device(credential) => Some(RouteEnd {
                reason: machines::dial_failed(credential),
                kind: None,
            }),
            Target::Local(_) | Target::Ssh { .. } => None,
        };
        Box::new(Ended {
            route,
            ..Ended::from(error)
        })
    })
}

fn serve(
    target: &Target,
    link: Link,
    client: &str,
    events: &EventSink,
    shared: &Shared,
    host: Option<Arc<Host>>,
) -> (Error, Option<Held>, Option<Duration>) {
    // A hold, wake or stop can close the connection from here on, the greeting included.
    shared.arm(Arc::clone(&link.close));
    let session = match Session::open(link, events.clone(), host, Arc::clone(&shared.moves)) {
        Ok(session) => session,
        Err(error) => return (error, None, None),
    };
    // Which engine answered is checked before `hello`: a connection that is held says nothing.
    if let Some(Admission::Hold(held)) = shared.gate.as_ref().map(|gate| gate(session.engine_id()))
    {
        session.rpc.close();
        return (session.wait(), Some(held), None);
    }
    let handshake = match target {
        Target::Local(_) | Target::Ssh { .. } => session.handshake(client),
        Target::Device(credential) => session.handshake_device(client, credential),
    };
    let started = handshake.and_then(|snapshot| {
        shared.set(Some(Arc::clone(&session.rpc)));
        shared.heard(Some(Said {
            machine: session.machine().map(|machine| machine.name),
            capabilities: snapshot.capabilities.clone(),
        }));
        let since = snapshot.cursor;
        shared.asks_for_code.store(
            crate::snapshot::offers(&snapshot.capabilities, EngineCapability::PairingCode),
            Ordering::Relaxed,
        );
        shared.signed_app_machine.store(
            matches!(target, Target::Ssh { .. }) && session.on_a_mac(),
            Ordering::Relaxed,
        );
        shared.on_a_mac.store(session.on_a_mac(), Ordering::Relaxed);
        events
            .send_blocking(Event::Connected(snapshot))
            .map_err(|_| Error::Disconnected)?;
        // A remote engine says what its machine is called, for the list of machines.
        if let Some(machine) = session.machine().filter(|_| !target.is_local()) {
            events
                .send_blocking(Event::Machine(machine))
                .map_err(|_| Error::Disconnected)?;
        }
        session.subscribe_events(since)
    });
    match started {
        Ok(()) => {
            let subscribed_at = Instant::now();
            (session.wait(), None, Some(subscribed_at.elapsed()))
        }
        Err(error) => {
            session.rpc.close();
            let reader = session.wait();
            if matches!(&error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::WebHostUnavailable)
            {
                shared.host_refused.store(true, Ordering::Relaxed);
            }
            // A handshake cut short by the connection ending is explained by how it ended.
            let explained = if matches!(error, Error::Disconnected) {
                reader
            } else {
                error
            };
            (explained, None, None)
        }
    }
}
