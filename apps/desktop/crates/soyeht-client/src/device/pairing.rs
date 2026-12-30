//! Pairing a device with an engine (ADR 0013, 0132): begin, check that the engine holds the key the
//! link named, prove the code, and wait for the person to allow access on the computer.

use super::{Credential, PairingFailure, PairingLink, bytes32, credential::verify};
use crate::{
    Error, Result,
    transport::{Closer, Link},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_protocol::{
    DeviceKind, EventName, PairBeginParams, PairBeginResult, PairProveParams, PairProveResult,
    PairResultEvent, Request, approval_code, client_policy, device_auth, frame::Frame, handshake,
    limits,
};
use std::{
    io::{Read, Write},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

/// The engine's pairing window.
const WINDOW: Duration = Duration::from_secs(limits::PAIRING_WINDOW_SECONDS as u64);
/// A request the engine does not answer in this time ends the attempt.
const REQUEST_DEADLINE: Duration = Duration::from_millis(client_policy::REQUEST_TIMEOUT_MS);
/// Connections tried before the pairing is given up: the tailnet can take a moment to carry a packet.
const ATTEMPTS: usize = 3;

/// What the person should see while the pairing waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// The fingerprint of this device's key, to compare with the one the computer shows.
    Fingerprint(String),
    /// The six digits the person types on a computer that cannot recognise its own app (ADR 0164).
    ApprovalCode(String),
    /// The engine has the proof and waits for the person to allow access.
    WaitingForApproval,
}

/// Ends a pairing that waits for the person. `stop` closes the connection the pairing is using, so the
/// wait ends at once; a pairing that was stopped never returns a credential, whatever the computer
/// answers afterwards.
#[derive(Default)]
pub struct Cancel {
    stopped: AtomicBool,
    close: Mutex<Option<Closer>>,
}

impl Cancel {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let close = self
            .close
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(close) = close {
            close();
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// The connection a stop must close. One that is stopped already is closed now.
    fn arm(&self, close: &Closer) {
        *self.close.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(close));
        if self.is_stopped() {
            close();
        }
    }

    fn cancelled(&self) -> Result<()> {
        if self.is_stopped() {
            Err(Error::Pairing(PairingFailure::Cancelled))
        } else {
            Ok(())
        }
    }
}

/// Pairs with the engine `text` names, calling the device `name` and saying what it is (`kind`: a
/// computer, a phone, a tablet; none says nothing, as a device did before the engine kept a kind).
/// Blocks until the person decides on the computer, the window expires, the attempt fails, or
/// `cancel` stops it.
pub fn pair(
    text: &str,
    name: &str,
    kind: Option<DeviceKind>,
    progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<Credential> {
    let link = super::parse_link(text).map_err(Error::Pairing)?;
    if name.is_empty() || name.len() > limits::DEVICE_NAME_BYTES {
        return Err(Error::Pairing(PairingFailure::InvalidName));
    }
    let mut seed = [0_u8; 32];
    getrandom::fill(&mut seed).map_err(|_| Error::Invalid("the system has no random numbers"))?;
    let key = SigningKey::from_bytes(&seed);
    let public = key.verifying_key();
    progress(Progress::Fingerprint(fingerprint(&public)));
    // A link of an engine that takes the window's id gets the id and never the code, whatever the
    // server dialed says of itself.
    let code_id = link.code_id();
    let begin = PairBeginParams {
        code: code_id.is_none().then(|| link.code.clone()),
        code_id,
        device_name: name.to_owned(),
        device_public_key: STANDARD.encode(public.as_bytes()),
        idempotency_key: Uuid::new_v4().to_string(),
        device_kind: kind.and_then(device_kind_text),
    };
    let deadline = Instant::now() + WINDOW;
    let mut pairing = Pairing {
        link: &link,
        name,
        key: &key,
        begin,
        prove: None,
        progress,
        cancel,
        deadline,
    };
    attempt_loop(deadline, Duration::from_secs(1), cancel, || pairing.once())
}

fn attempt_loop(
    deadline: Instant,
    retry_delay: Duration,
    cancel: &Cancel,
    mut once: impl FnMut() -> Result<Credential>,
) -> Result<Credential> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let outcome = once();
        // A stopped pairing never returns a credential, however it ended.
        cancel.cancelled()?;
        match outcome {
            Ok(credential) => return Ok(credential),
            Err(Error::Io(_) | Error::Disconnected) if Instant::now() >= deadline => {
                return Err(Error::Pairing(PairingFailure::Expired));
            }
            Err(Error::Io(_) | Error::Disconnected) if attempt < ATTEMPTS => {
                std::thread::sleep(retry_delay);
            }
            Err(error) => return Err(error),
        }
    }
}

/// A kind as `pair.begin` carries it: its name as text, which an older engine ignores when it does
/// not know it. A kind this build cannot name says nothing.
fn device_kind_text(kind: DeviceKind) -> Option<String> {
    match serde_json::to_value(kind) {
        Ok(Value::String(text)) => Some(text),
        _ => None,
    }
}

/// SHA-256 of the key, in hex: what both screens show for the person to compare.
fn fingerprint(key: &VerifyingKey) -> String {
    Sha256::digest(key.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One pairing, which may take more than one connection: the proof made on the first is the one the
/// later ones send, so that the engine's answer to a repeated request is the same.
struct Pairing<'a> {
    link: &'a PairingLink,
    name: &'a str,
    key: &'a SigningKey,
    begin: PairBeginParams,
    prove: Option<PairProveParams>,
    progress: &'a mut dyn FnMut(Progress),
    cancel: &'a Cancel,
    deadline: Instant,
}

impl Pairing<'_> {
    fn once(&mut self) -> Result<Credential> {
        let Link {
            mut reader,
            writer,
            close,
        } = super::connect(self.link.address)?;
        let _closing = Closing(Arc::clone(&close));
        self.cancel.arm(&close);
        self.cancel.cancelled()?;
        let _window = Watch::over(&close, self.deadline);
        let mut wire = Wire {
            reader: &mut reader,
            writer,
            close: &close,
            results: Vec::new(),
            next: 0,
        };
        wire.greeting(&self.link.engine_id)?;
        let answer: PairBeginResult =
            serde_json::from_value(wire.call(&Request::PairBegin(self.begin.clone()))?)?;
        let challenge =
            bytes32(&answer.challenge).ok_or(Error::Pairing(PairingFailure::Unexpected))?;
        let engine_key = device_auth::verifying_key(&self.link.engine_key)
            .ok_or(Error::Pairing(PairingFailure::InvalidLink))?;
        let device_key = self.key.verifying_key();
        // Only the engine whose key the link named can sign this, and the device proves that it
        // knows the code only after it has (ADR 0132).
        let signed =
            device_auth::engine_pair_bytes(&answer.request_id, &challenge, device_key.as_bytes());
        let proof = answer
            .engine_proof
            .as_deref()
            .ok_or(Error::Pairing(PairingFailure::EngineTooOld))?;
        verify(&engine_key, &signed, proof)?;
        if self.prove.is_none() {
            let mac = device_auth::pair_proof(
                &self.link.code,
                device_key.as_bytes(),
                &challenge,
                self.name,
            )
            .ok_or(Error::Invalid("the pairing proof could not be made"))?;
            self.prove = Some(PairProveParams {
                request_id: answer.request_id.clone(),
                proof: mac,
                idempotency_key: Uuid::new_v4().to_string(),
            });
        }
        let prove = self
            .prove
            .clone()
            .filter(|prove| prove.request_id == answer.request_id)
            .ok_or(Error::Pairing(PairingFailure::Unexpected))?;
        let proved: PairProveResult =
            serde_json::from_value(wire.call(&Request::PairProve(prove))?)?;
        // What is not six digits is not a code, and is not shown.
        if let Some(code) = proved
            .approval_code
            .as_deref()
            .and_then(approval_code::grouped)
        {
            (self.progress)(Progress::ApprovalCode(code));
        }
        (self.progress)(Progress::WaitingForApproval);
        let result = wire.result(&answer.request_id, self.cancel, self.deadline)?;
        match (result.approved, result.device_token, result.device_id) {
            (true, Some(token), Some(device)) => {
                Ok(Credential::made(self.link, device, token, self.key))
            }
            _ => Err(Error::Pairing(PairingFailure::Refused(
                result
                    .reason
                    .unwrap_or_else(|| "The computer did not allow access.".to_owned()),
            ))),
        }
    }
}

/// Closes the connection when an attempt ends, however it ends: nothing else would, and the engine
/// would wait on it.
struct Closing(Arc<dyn Fn() + Send + Sync>);

impl Drop for Closing {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Ends the connection when the pairing window runs out, so that no read waits for ever.
struct Watch(mpsc::Sender<()>);

impl Watch {
    fn over(close: &Arc<dyn Fn() + Send + Sync>, deadline: Instant) -> Self {
        let (done, wait) = mpsc::channel::<()>();
        let close = Arc::clone(close);
        std::thread::spawn(move || {
            while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                if wait.recv_timeout(remaining) != Err(mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
            }
            close();
        });
        Self(done)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The thread may have ended already, and then there is nothing left to stop.
        self.0.send(()).unwrap_or_default();
    }
}

/// The exchange on one connection, a request and its answer at a time.
struct Wire<'a> {
    reader: &'a mut Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    close: &'a Arc<dyn Fn() + Send + Sync>,
    /// `pair.result events that arrived while a request was waiting for its answer.
    results: Vec<PairResultEvent>,
    next: u64,
}

impl Wire<'_> {
    fn push_result(&mut self, message: &Value) -> Result<()> {
        if message.get("method").and_then(Value::as_str) == Some(EventName::PairResult.as_str()) {
            self.results
                .push(serde_json::from_value(message["params"].clone())?);
        }
        Ok(())
    }

    fn frame(&mut self) -> Result<Value> {
        match Frame::read_from(&mut *self.reader)? {
            Some(Frame::Json(bytes)) => Ok(serde_json::from_slice(&bytes)?),
            Some(_) => Err(Error::Pairing(PairingFailure::Unexpected)),
            None => Err(Error::Disconnected),
        }
    }

    fn greeting(&mut self, engine_id: &str) -> Result<()> {
        let greeting = self.frame()?;
        let challenge = handshake::expect_challenge(&greeting)?;
        if challenge.engine_id == engine_id {
            Ok(())
        } else {
            Err(Error::Pairing(PairingFailure::Unexpected))
        }
    }

    fn call(&mut self, request: &Request) -> Result<Value> {
        let Value::Object(mut body) = serde_json::to_value(request)? else {
            return Err(Error::Invalid("request is not an object"));
        };
        self.next += 1;
        body.insert("jsonrpc".into(), json!("2.0"));
        body.insert("id".into(), json!(self.next));
        Frame::Json(serde_json::to_vec(&Value::Object(body))?).write_to(&mut self.writer)?;
        self.writer.flush()?;
        // The engine answers at once; a connection that does not is replaced.
        let _deadline = Watch::over(self.close, Instant::now() + REQUEST_DEADLINE);
        loop {
            let message = self.frame()?;
            self.push_result(&message)?;
            if message.get("id").and_then(Value::as_u64) != Some(self.next) {
                continue;
            }
            return match message.get("error") {
                Some(error) => Err(Error::Remote(serde_json::from_value(error.clone())?)),
                None => Ok(message["result"].clone()),
            };
        }
    }

    /// The person's answer for `request_id`.
    fn result(
        &mut self,
        request_id: &str,
        cancel: &Cancel,
        deadline: Instant,
    ) -> Result<PairResultEvent> {
        loop {
            if let Some(found) = self.results.iter().position(|r| r.request_id == request_id) {
                return Ok(self.results.swap_remove(found));
            }
            if Instant::now() >= deadline {
                return Err(Error::Pairing(PairingFailure::Expired));
            }
            cancel.cancelled()?;
            let message = self.frame()?;
            self.push_result(&message)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_the_deadline_any_disconnect_is_expired_without_retrying() {
        let cancel = Cancel::default();
        let passed = Instant::now();
        let mut tries = 0;
        let result = attempt_loop(passed, Duration::ZERO, &cancel, || {
            tries += 1;
            Err(Error::Disconnected)
        });
        assert_eq!(tries, 1);
        assert!(matches!(
            result,
            Err(Error::Pairing(PairingFailure::Expired))
        ));

        let mut io_tries = 0;
        let io_result = attempt_loop(passed, Duration::ZERO, &cancel, || {
            io_tries += 1;
            Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "closed",
            )))
        });
        assert_eq!(io_tries, 1);
        assert!(matches!(
            io_result,
            Err(Error::Pairing(PairingFailure::Expired))
        ));
    }

    #[test]
    fn before_the_deadline_a_disconnect_retries_as_before() {
        let cancel = Cancel::default();
        let future = Instant::now() + Duration::from_secs(60);
        let mut tries = 0;
        let result = attempt_loop(future, Duration::ZERO, &cancel, || {
            tries += 1;
            Err(Error::Disconnected)
        });
        assert_eq!(tries, ATTEMPTS);
        assert!(matches!(result, Err(Error::Disconnected)));
    }
}
