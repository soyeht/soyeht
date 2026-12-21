//! How terminal input goes to the engine in pieces, and what happens when the terminal takes none
//! of a piece (`acceptedBytes` of 0: the child is not reading and its input has no room). The
//! same piece is sent again after a wait that doubles up to a ceiling, each time as a new
//! request (the engine keeps the receipt of 0 under the old idempotency key), so what was typed
//! later stays behind it, in order. After `TERMINAL_INPUT_STALL_MS` of waiting the rest is not
//! sent and the person is told. The shared case is `contracts/vectors/input-retry.json`; the Mac and iOS
//! clients (`TerminalInputQueue`) follow the same rule.

use crate::error::{Error, Result};
use soyeht_protocol::client_policy::{
    TERMINAL_INPUT_RETRY_CEILING_MS, TERMINAL_INPUT_RETRY_DELAY_MS, TERMINAL_INPUT_STALL_MS,
};
use std::time::Duration;

/// The waits before a piece the terminal did not take is sent again.
struct Waits {
    next: Duration,
    waited: Duration,
}

impl Waits {
    fn new() -> Self {
        Self {
            next: Duration::from_millis(TERMINAL_INPUT_RETRY_DELAY_MS),
            waited: Duration::ZERO,
        }
    }

    /// The wait before the next try, or `None` once the waits have added up to the stall.
    fn next(&mut self) -> Option<Duration> {
        if self.waited >= Duration::from_millis(TERMINAL_INPUT_STALL_MS) {
            return None;
        }
        let wait = self.next;
        self.waited += wait;
        self.next = (wait * 2).min(Duration::from_millis(TERMINAL_INPUT_RETRY_CEILING_MS));
        Some(wait)
    }
}

/// Sends `bytes` in pieces of at most `chunk` bytes. `send` takes a piece and returns how many of
/// its bytes the engine accepted; `wait` pauses between tries of a piece that took none.
pub(crate) fn send_pieces(
    bytes: &[u8],
    chunk: usize,
    mut send: impl FnMut(&[u8]) -> Result<usize>,
    mut wait: impl FnMut(Duration),
) -> Result<()> {
    let mut offset = 0;
    let mut waits = Waits::new();
    while offset < bytes.len() {
        let piece = &bytes[offset..bytes.len().min(offset + chunk)];
        let accepted = send(piece)?;
        if accepted > piece.len() {
            return Err(Error::Invalid(
                "the engine accepted an impossible number of bytes",
            ));
        }
        if accepted == 0 {
            wait(waits.next().ok_or(Error::TerminalNotTakingInput)?);
            continue;
        }
        offset += accepted;
        waits = Waits::new();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{millis, vector};

    #[test]
    fn a_terminal_that_takes_nothing_is_retried_on_the_shared_waits_and_then_reported() {
        let vector = vector("input-retry");
        let mut requests = 0;
        let mut waited = Vec::new();
        let outcome = send_pieces(
            b"pasted",
            16,
            |_| {
                requests += 1;
                Ok(0)
            },
            |wait| waited.push(wait.as_millis()),
        );
        assert!(matches!(outcome, Err(Error::TerminalNotTakingInput)));
        assert_eq!(waited, millis(&vector["waitsMs"]));
        assert_eq!(
            requests,
            usize::try_from(vector["requestsBeforeGivingUp"].as_u64().unwrap()).unwrap()
        );
        assert_eq!(
            u128::from(TERMINAL_INPUT_STALL_MS),
            u128::from(vector["stallMs"].as_u64().unwrap())
        );
    }

    #[test]
    fn a_piece_taken_after_a_wait_goes_on_in_order_with_the_waits_started_over() {
        let mut answers = [0, 0, 4, 0, 2].into_iter();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        let mut waits = 0;
        send_pieces(
            b"abcdef",
            4,
            |piece| {
                sent.push(piece.to_vec());
                Ok(answers.next().unwrap())
            },
            |_| waits += 1,
        )
        .unwrap();
        assert_eq!(
            sent,
            [
                b"abcd".to_vec(),
                b"abcd".to_vec(),
                b"abcd".to_vec(),
                b"ef".to_vec(),
                b"ef".to_vec()
            ]
        );
        assert_eq!(waits, 3);
    }

    #[test]
    fn more_bytes_than_were_sent_is_an_error_and_is_not_retried() {
        let mut requests = 0;
        let outcome = send_pieces(
            b"ab",
            16,
            |_| {
                requests += 1;
                Ok(3)
            },
            |_| panic!("waited"),
        );
        assert!(matches!(outcome, Err(Error::Invalid(_))));
        assert_eq!(requests, 1);
    }

    #[test]
    fn a_failure_of_the_request_ends_the_input_at_once() {
        let outcome = send_pieces(
            b"ab",
            16,
            |_| Err(Error::Disconnected),
            |_| panic!("waited"),
        );
        assert!(matches!(outcome, Err(Error::Disconnected)));
    }
}
