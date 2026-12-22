//! `Input` and `GuardedInput`: the bytes the engine writes to a process, and the check that a
//! terminal still runs the program they are meant for (ADR 0205).

use super::{State, error, foreground::readable, lock};
use crate::{Error, Result, wire::Response, wire_kind};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_protocol::limits;
use std::{
    io::{self, Write},
    sync::atomic::Ordering,
};

/// How many receipts of inputs the engine may leave unconfirmed.
const MAX_RECEIPTS: usize = 1024;

/// Writes `bytes` (in base64) once: the answer to a request that repeats an accepted one is the receipt of the
/// first. With `expected_pid` it is written only while that process still has the terminal, and a
/// refused input leaves no receipt, since nothing was written. Without it nothing is asked of the
/// system but the write.
pub(super) fn write(
    state: &mut State,
    instance_id: String,
    bytes: String,
    operation_key: String,
    fingerprint: String,
    expected_pid: Option<u32>,
) -> Result<Response> {
    if operation_key.is_empty() || operation_key.len() > 128 || fingerprint.len() > 128 {
        return Ok(error(wire_kind::INVALID_PARAMS, "invalid input identity"));
    }
    if let Some((prior_instance, prior_fingerprint, accepted)) = state.inputs.get(&operation_key) {
        return Ok(
            if prior_instance == &instance_id && prior_fingerprint == &fingerprint {
                Response::Accepted { bytes: *accepted }
            } else {
                error(wire_kind::IDEMPOTENCY_CONFLICT, "input identity reused")
            },
        );
    }
    if state.inputs.len() >= MAX_RECEIPTS {
        return Ok(error(
            "input_pending_limit",
            "confirm previous input receipts before submitting more",
        ));
    }
    let Some(live) = state.live.get(&instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    if live.exited.load(Ordering::Acquire) {
        return Ok(error(wire_kind::PROCESS_EXITED, "process has exited"));
    }
    let bytes = STANDARD
        .decode(bytes)
        .map_err(|_| Error::InvalidBase64Input)?;
    if bytes.len() > limits::TERMINAL_PAYLOAD_BYTES {
        return Ok(error(wire_kind::INPUT_TOO_LARGE, "input exceeds 64 KiB"));
    }
    let guard = match (expected_pid, &live.resizer) {
        (None, _) => None,
        (Some(pid), Some(terminal)) => Some((terminal, lock(&live.child, "child")?, pid)),
        (Some(_), None) => {
            return Ok(error(
                wire_kind::WRONG_PROCESS_KIND,
                "terminal PTY required",
            ));
        }
    };
    let mut output = lock(&live.output, "output")?;
    let mut master = lock(&live.master, "master")?;
    // Every lock is held by now, so that nothing of the supervisor stands between the check and the
    // write.
    if let Some((terminal, child, pid)) = &guard
        && readable(live, terminal.still_runs(child, *pid)) != Some(true)
    {
        return Ok(error(
            wire_kind::FOREGROUND_CHANGED,
            "the terminal does not run the expected process any more",
        ));
    }
    let count = match master.write(&bytes) {
        Ok(count) => count,
        Err(failure) if failure.kind() == io::ErrorKind::WouldBlock => 0,
        Err(failure) => return Err(failure.into()),
    };
    if let Some(pending) = &mut output.pending {
        pending.input(&bytes[..count]);
    }
    drop((master, output, guard));
    state
        .inputs
        .insert(operation_key, (instance_id, fingerprint, count));
    Ok(Response::Accepted { bytes: count })
}
