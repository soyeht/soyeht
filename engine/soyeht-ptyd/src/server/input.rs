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
            wire_kind::INPUT_PENDING_LIMIT,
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
    if expected_pid.is_some() && bytes.is_empty() {
        // `Foreground` is the question; an input that writes nothing would only look accepted.
        return Ok(error(
            wire_kind::INVALID_PARAMS,
            "a guarded input holds at least one byte",
        ));
    }
    let expected = match (expected_pid, &live.resizer) {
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
    if let Some((terminal, child, pid)) = &expected
        && readable(live, terminal.has_terminal(child, *pid)) != Some(true)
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
    drop((master, output, expected));
    state
        .inputs
        .insert(operation_key, (instance_id, fingerprint, count));
    Ok(Response::Accepted { bytes: count })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{child::Reach, pty::Resizer, server::test_rig::state_with_one_process};
    use std::fs::File;

    #[test]
    fn a_terminal_that_cannot_be_asked_takes_no_guarded_input() {
        let path = std::env::temp_dir().join(format!("soyeht-input-{}", uuid::Uuid::new_v4()));
        // Not a terminal, so asking for its foreground group fails.
        let unreadable = Resizer::over(File::open("/dev/null").unwrap());
        let (mut state, directory) =
            state_with_one_process(File::create(&path).unwrap(), Some(unreadable));
        let mut send = |key: &str, bytes: &str, expected_pid| {
            let bytes = STANDARD.encode(bytes);
            let answer = write(
                &mut state,
                "one".into(),
                bytes,
                key.into(),
                "f".into(),
                expected_pid,
            );
            (answer.unwrap(), state.inputs.len())
        };

        let (refused, receipts) = send("guarded", "refused", Some(1));
        assert!(
            matches!(&refused, Response::Error { kind, .. } if kind == wire_kind::FOREGROUND_CHANGED),
            "{refused:?}"
        );
        assert_eq!(receipts, 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        // An empty one is not a question: it is refused for what it is, before the terminal is asked.
        let (empty, _) = send("empty", "", Some(1));
        assert!(
            matches!(&empty, Response::Error { kind, .. } if kind == wire_kind::INVALID_PARAMS),
            "{empty:?}"
        );
        // The same process takes an input with no guard.
        let (accepted, receipts) = send("plain", "typed", None);
        assert!(matches!(accepted, Response::Accepted { bytes: 5 }));
        assert_eq!(receipts, 1);
        assert_eq!(std::fs::read(&path).unwrap(), b"typed");

        let live = &state.live["one"];
        assert!(live.foreground_unreadable.load(Ordering::Relaxed));
        assert!(live.child.lock().unwrap().end(Reach::Group));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}
