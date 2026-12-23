//! Reading and writing one connection's frames.

use crate::{
    core::Core,
    core_lock::{self, Shared},
    errors,
    model::Connected,
    outbox::{self, CloseReason},
    transport,
};
use soyeht_platform::log;
use soyeht_protocol::frame::Frame;
use std::time::Duration;

impl Core {
    /// The client of a connection that is still open, which everything a connection sends is asked
    /// for: a request, an attachment frame, a web host's response.
    pub(crate) fn open_client(&self, connection: &str) -> errors::Result<&Connected> {
        self.clients
            .get(connection)
            .filter(|client| !client.outbox.is_closed())
            .ok_or_else(|| errors::unauthorized("Connection closed"))
    }
}

/// Reads the next frame. Until the handshake completes it is bounded by a
/// deadline; afterwards (`authenticated`, which never reverts) the read takes
/// no Core lock, so a signed-in client's frames cost no extra hop.
pub(crate) async fn next_frame(
    core: &Shared,
    id: &str,
    reader: &mut transport::Reader,
    authenticated: &mut bool,
) -> Result<Frame, CloseReason> {
    let connection = id.to_owned();
    let wait = if *authenticated {
        None
    } else {
        handshake_wait(core, connection).await?
    };
    *authenticated |= wait.is_none();
    let result = if let Some(wait) = wait {
        tokio::time::timeout(wait, reader.next())
            .await
            .map_err(|_| CloseReason::HandshakeTimeout)?
    } else {
        reader.next().await
    };
    match result {
        Ok(Some(frame)) => Ok(frame),
        Ok(None) => Err(CloseReason::PeerClosed),
        // ignored: `ReadError` is the reason the close record logs; the transport's text can carry addresses.
        Err(_) => Err(CloseReason::ReadError),
    }
}

/// The read deadline while a connection has not finished its handshake.
async fn handshake_wait(
    core: &Shared,
    connection: String,
) -> Result<Option<Duration>, CloseReason> {
    core_lock::with(core, "read_wait", move |core| {
        let client = core
            .clients
            .get(&connection)
            .ok_or_else(|| errors::internal("Connection disappeared"))?;
        Ok(if client.actor.is_some() {
            None
        } else if client.pair_request.is_some() {
            Some(Duration::from_secs(600))
        } else {
            Some(Duration::from_secs(5))
        })
    })
    .await
    .map_err(|_| CloseReason::WorkerFailed)
}

/// Writes what the connection is sent until it closes, and says why it did.
pub(crate) async fn write_frames(
    mut receiver: outbox::Receiver,
    mut writer: transport::Writer,
) -> CloseReason {
    let reason = loop {
        let mut packet = match receiver.next().await {
            Ok(Some(packet)) => packet,
            Ok(None) => {
                break receiver
                    .close_reason()
                    .unwrap_or(CloseReason::WriterStopped);
            }
            Err(error) => {
                log::failure("engine.connection_writer_failed", &error);
                break CloseReason::WorkerFailed;
            }
        };
        if !packet.is_current() {
            continue;
        }
        if let Some(reason) = packet.closes_connection() {
            if matches!(
                tokio::time::timeout_at(receiver.last_frame_by(), writer.write(&packet.frame))
                    .await,
                Ok(Ok(()))
            ) {
                receiver.last_frame_written();
            }
            break reason;
        }
        let result = tokio::select! {
            result=writer.write(&packet.frame)=>result,
            reason=receiver.closed()=>{
                break reason;
            }
        };
        match result {
            Ok(()) => packet.written(),
            // ignored: the close reason is the record: it is logged when the connection closes.
            Err(_) => break CloseReason::WriteError,
        }
    };
    // ignored: bounded best effort; the reason below already says why the connection ended.
    let _ = tokio::time::timeout(outbox::CLOSE_WRITER, writer.close()).await;
    reason
}
