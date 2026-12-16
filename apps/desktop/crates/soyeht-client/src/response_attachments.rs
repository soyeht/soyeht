//! The attachments that come before the answers that name them (contract 08, response
//! attachments). The engine queues the frames of an attachment and its answer on one queue and the
//! plain answers on another, which it serves first, so a plain answer can come between the frames
//! and the answer that names them: the frames are kept until their own answer arrives. A plain
//! answer or an error drops nothing. A transfer is dropped when it is handed over, when it is older
//! than `ageMs`, and, with every other one held, when a frame would pass the caps on the transfers
//! or the bytes held, so a peer that never names what it sends cannot make a client hold more than
//! the caps. The Swift clients pass the same cases (`contracts/vectors/response-attachments.json`).

use soyeht_protocol::client_policy::{
    RESPONSE_ATTACHMENTS_AGE_MS, RESPONSE_ATTACHMENTS_BYTES, RESPONSE_ATTACHMENTS_TRANSFERS,
};
use std::time::{Duration, Instant};

/// Why an answer did not get the attachment it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// No transfer with that id is held: it never came, it was dropped, or it was handed over.
    Nothing,
    /// The bytes held are not the count the answer declares; the transfer is dropped.
    Incomplete,
}

impl Missing {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Nothing => "missing",
            Self::Incomplete => "incomplete",
        }
    }
}

struct Held {
    id: [u8; 16],
    bytes: Vec<u8>,
    first: Instant,
}

#[derive(Default)]
pub struct ResponseAttachments {
    held: Vec<Held>,
}

impl ResponseAttachments {
    fn expire(&mut self, now: Instant) {
        let age = Duration::from_millis(RESPONSE_ATTACHMENTS_AGE_MS);
        self.held
            .retain(|held| now.saturating_duration_since(held.first) <= age);
    }

    /// A frame of the transfer `id`.
    pub fn accept(&mut self, id: [u8; 16], chunk: &[u8], now: Instant) {
        self.expire(now);
        let known = self.held.iter().position(|held| held.id == id);
        let transfers = self.held.len() + usize::from(known.is_none());
        let bytes: usize = self.held.iter().map(|held| held.bytes.len()).sum();
        let past = u64::try_from(transfers).is_ok_and(|n| n > RESPONSE_ATTACHMENTS_TRANSFERS)
            || bytes.saturating_add(chunk.len()) > RESPONSE_ATTACHMENTS_BYTES;
        if past {
            self.held.clear();
            return;
        }
        match known {
            Some(at) => self.held[at].bytes.extend_from_slice(chunk),
            None => self.held.push(Held {
                id,
                bytes: chunk.to_vec(),
                first: now,
            }),
        }
    }

    /// The bytes of the transfer `id`, which an answer says are `declared` bytes.
    pub fn take(
        &mut self,
        id: [u8; 16],
        declared: usize,
        now: Instant,
    ) -> Result<Vec<u8>, Missing> {
        self.expire(now);
        let at = self
            .held
            .iter()
            .position(|held| held.id == id)
            .ok_or(Missing::Nothing)?;
        let held = self.held.remove(at);
        if held.bytes.len() == declared {
            Ok(held.bytes)
        } else {
            Err(Missing::Incomplete)
        }
    }
}

#[cfg(test)]
mod tests;
