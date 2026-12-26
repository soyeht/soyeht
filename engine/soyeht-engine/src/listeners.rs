//! The loops that accept the connections of the engine's listeners and hand each to
//! [`connection`](crate::server).

use crate::{
    accept_loop::Failures,
    admission::Admission,
    agents::sender_line::PeerProcess,
    core::Core,
    core_lock::Shared,
    outbox::Outbox,
    pairing_peers::{ListenerKind, Peer},
    server::{CatalogJob, connection},
    streak::Streak,
    transport, ui_attestation,
};
use soyeht_platform::local::asynchronous::{Listener, Stream, same_user};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::profile::Profile;
use std::{io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

const NO_DELAY_FAILED_EVENT: &str = "engine.no_delay_failed";

fn local_peer_audit_token(stream: &Stream) -> Option<ui_attestation::PeerAuditToken> {
    same_user(stream)
        .then(|| ui_attestation::peer_audit_token(stream))
        .flatten()
}

/// Where a connection came from, as its listener saw it.
pub(crate) enum Origin {
    /// The local endpoint: whether the signed app opened it, and which process did.
    Local {
        signed_ui: bool,
        process: PeerProcess,
    },
    Network(Peer),
}

impl Origin {
    pub(crate) fn is_local(&self) -> bool {
        matches!(self, Self::Local { .. })
    }

    /// Registers the connection, whose messages go to `outbox`, and gives its id.
    pub(crate) fn connect(self, core: &mut Core, outbox: Outbox) -> crate::errors::Result<String> {
        match self {
            Self::Local { signed_ui, process } => {
                let id = core.connect(true, signed_ui, outbox)?;
                if let Some(client) = core.clients.get_mut(&id) {
                    client.process = process;
                }
                Ok(id)
            }
            Self::Network(peer) => {
                let id = core.connect(false, false, outbox)?;
                crate::pairing_gate::note_peer(core, &id, peer);
                Ok(id)
            }
        }
    }
}

/// What every accepted connection shares.
#[derive(Clone)]
pub(crate) struct Accept {
    pub(crate) profile: &'static Profile,
    pub(crate) core: Shared,
    pub(crate) admission: Admission,
    pub(crate) catalog_tx: mpsc::Sender<CatalogJob>,
}

/// Accepts the connections of this user on the local endpoint, for as long as the engine runs.
pub(crate) async fn serve_local(mut local: Listener, accept: Accept) -> crate::errors::Result<()> {
    let Accept {
        profile,
        core,
        admission,
        catalog_tx,
    } = accept;
    let mut failures = Failures::new("local");
    loop {
        let stream = failures.next(&mut local).await?;
        let Some(peer_audit_token) = local_peer_audit_token(&stream) else {
            continue;
        };
        let Some(slot) = admission.local() else {
            continue;
        };
        let core = Arc::clone(&core);
        let catalog_tx = catalog_tx.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let process = PeerProcess::of(&stream);
            let signed_ui = tokio::task::spawn_blocking(move || {
                ui_attestation::signed_ui_peer(peer_audit_token, profile)
            })
            .await
            .unwrap_or(false);
            let (reader, writer) = transport::local(stream);
            let origin = Origin::Local { signed_ui, process };
            connection(core, catalog_tx, origin, reader, writer).await;
        });
    }
}

/// The next connection of a network listener, set to send each frame at once.
///
/// A key typed on a device gets two small frames back: the answer to its request and the terminal's
/// echo. Left to the system's default, the second waits until the device acknowledges the first
/// (Nagle's algorithm), and a device delays that acknowledgement when it has nothing to send, so
/// every echo arrived tens of milliseconds late. The local loopback endpoint already sends at once
/// (`soyeht_platform::local`).
///
/// A connection that cannot take the option is still served, only slower; the failure is logged by
/// its kind, once per run of failures.
async fn next_remote(
    listener: &mut TcpListener,
    failures: &mut Failures,
    no_delay: &mut Streak,
) -> io::Result<(TcpStream, SocketAddr)> {
    let (stream, peer) = failures.next(listener).await?;
    match stream.set_nodelay(true) {
        Ok(()) => {
            no_delay.succeed();
        }
        Err(error) => {
            if no_delay.fail(&error.failure_kind()) {
                log::failure(NO_DELAY_FAILED_EVENT, &error);
            }
        }
    }
    Ok((stream, peer))
}

/// Accepts the connections of a TCP listener for as long as the engine runs. A failed `accept` is
/// logged and waited out; a listener that cannot recover ends with its error (`accept_loop`).
pub(crate) async fn serve_tcp(
    mut listener: TcpListener,
    accept: Accept,
    kind: ListenerKind,
) -> io::Result<()> {
    let mut failures = Failures::new(
        listener
            .local_addr()
            .map_or_else(|_| "tcp".to_owned(), |address| address.to_string()),
    );
    let mut no_delay = Streak::once();
    loop {
        let (stream, peer) = next_remote(&mut listener, &mut failures, &mut no_delay).await?;
        let Some(slot) = accept.admission.remote(peer.ip()) else {
            continue;
        };
        let (core, catalog_tx) = (Arc::clone(&accept.core), accept.catalog_tx.clone());
        // What `peer_addr` says, and nothing a client sends: no header or protocol line names it.
        let peer = Peer::new(kind, peer.ip());
        tokio::spawn(async move {
            let _slot = slot;
            let websocket = transport::websocket(stream);
            if let Ok(Ok((reader, writer))) =
                tokio::time::timeout(Duration::from_secs(5), websocket).await
            {
                connection(core, catalog_tx, Origin::Network(peer), reader, writer).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_connection_from_the_network_sends_each_frame_at_once() {
        let mut listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut failures = Failures::new("test".to_owned());
        let mut no_delay = Streak::once();

        // The system's default delays small writes: without the option this test proves nothing.
        let plain = TcpStream::connect(address).await.unwrap();
        let (untouched, _) = listener.accept().await.unwrap();
        assert!(!untouched.nodelay().unwrap());
        drop((plain, untouched));

        let device = TcpStream::connect(address).await.unwrap();
        let (accepted, peer) = next_remote(&mut listener, &mut failures, &mut no_delay)
            .await
            .unwrap();
        assert!(accepted.nodelay().unwrap());
        assert_eq!(peer, device.local_addr().unwrap());
        assert_eq!(no_delay.attempts(), 0);
    }
}
