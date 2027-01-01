#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod bridge;
mod error;
pub mod flags;
pub use error::{Error, Result};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use soyeht_platform::local::{Stream, connect};
use soyeht_protocol::{
    StateSnapshotPartEvent, Welcome, event,
    frame::{read_json, write_json},
    handshake, method,
    profile::ENGINE_SOCKET,
    snapshot::SnapshotAssembler,
};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Client {
    socket: Stream,
    next: u64,
    directory: PathBuf,
    binding: Option<String>,
    client_name: &'static str,
    patience: Patience,
}

/// How long one read or write of the socket waits, and how many times a request is tried.
#[derive(Clone, Copy)]
struct Patience {
    io: Duration,
    attempts: u64,
}

const COMMAND: Patience = Patience {
    io: Duration::from_secs(10),
    attempts: 4,
};

/// More than the engine gives the read of who asks (5 s) and that of the terminals (20 s).
const MESSAGE_TIMEOUT: Duration = Duration::from_secs(30);

/// A hook the harness waits for, before every tool call among others, says what it has to once
/// and gives up: the next hook of a dialog or a turn tells the engine again.
const SESSION_HOOK: Patience = Patience {
    io: handshake::HOOK_IO_TIMEOUT,
    attempts: 1,
};
/// [`SESSION_HOOK`] with one retry, for the bind of the session: no later hook says it again. The
/// deadline of the whole hook (`handshake::HOOK_DEADLINE`) cuts the second try short when there is
/// no room for it.
const SESSION_BIND: Patience = Patience {
    io: handshake::HOOK_IO_TIMEOUT,
    attempts: 2,
};
pub use soyeht_protocol::snapshot::Snapshot;

impl Client {
    pub fn connect(directory: &Path) -> Result<Self> {
        Self::connect_as(directory, None, "soyeht-cli", COMMAND)
    }

    pub fn connect_bound(directory: &Path, binding: &str) -> Result<Self> {
        Self::connect_as(directory, Some(binding), "soyeht-cli", COMMAND)
    }

    /// [`Client::connect_bound`] for `__session-hook`.
    pub fn connect_session_hook(directory: &Path, binding: &str) -> Result<Self> {
        Self::connect_as(directory, Some(binding), "soyeht-cli", SESSION_HOOK)
    }

    /// From here on the requests of a session hook are tried again once.
    pub fn retry_the_bind(&mut self) {
        self.patience = SESSION_BIND;
    }

    pub fn connect_hook(directory: &Path) -> Result<Self> {
        Self::connect_as(directory, None, "soyeht-hook", SESSION_HOOK)
    }

    fn connect_as(
        directory: &Path,
        binding: Option<&str>,
        client_name: &'static str,
        patience: Patience,
    ) -> Result<Self> {
        let socket = connect(&directory.join(ENGINE_SOCKET))?;
        socket.set_read_timeout(Some(patience.io))?;
        socket.set_write_timeout(Some(patience.io))?;
        let mut client = Self {
            socket,
            next: 0,
            directory: directory.into(),
            binding: binding.map(str::to_owned),
            client_name,
            patience,
        };
        handshake::expect_challenge(&client.read()?)?;
        let hello = serde_json::to_value(handshake::hello(
            client_name,
            env!("CARGO_PKG_VERSION"),
            binding,
        ))?;
        let welcome: Welcome = client.request(method::HELLO, hello)?;
        handshake::expect_welcome(&welcome, binding.is_some())?;
        Ok(client)
    }
    fn read(&mut self) -> Result<Value> {
        read_json(&mut self.socket)?.ok_or(Error::UnexpectedFrame)
    }

    fn reply_timeout(&self, method: &str) -> Duration {
        if method == method::AGENT_MESSAGE {
            MESSAGE_TIMEOUT
        } else {
            self.patience.io
        }
    }

    fn begin(&mut self, method: &str, params: Value) -> Result<u64> {
        soyeht_protocol::validate::parameters(method, &params)?;
        self.next = self.next.checked_add(1).ok_or(Error::RequestIdExhausted)?;
        write_json(
            &mut self.socket,
            &json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params}),
        )?;
        Ok(self.next)
    }

    fn with_retry<T>(
        &mut self,
        may_ask_again: impl Fn(&Error) -> bool,
        mut run: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut reconnect = false;
        let attempts = self.patience.attempts;
        for attempt in 0..attempts {
            if reconnect {
                std::thread::sleep(Duration::from_millis(500 * attempt));
                let again = Self::connect_as(
                    &self.directory,
                    self.binding.as_deref(),
                    self.client_name,
                    self.patience,
                );
                match again {
                    Ok(client) => *self = client,
                    Err(error) if attempt + 1 < attempts && retryable(&error) => {
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            match run(self) {
                Err(error) if attempt + 1 < attempts && may_ask_again(&error) => {
                    reconnect = true;
                }
                result => return result,
            }
        }
        Err(Error::AttemptsExhausted)
    }

    pub fn request<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
        self.with_retry(
            |error| may_ask_again(method, error),
            |client| client.request_once(method, params.clone()),
        )
    }

    fn request_once<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
        self.socket
            .set_read_timeout(Some(self.reply_timeout(method)))?;
        let id = self.begin(method, params)?;
        loop {
            let response = self.read()?;
            if response["id"] == id {
                return result(response);
            }
        }
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        self.with_retry(retryable, Self::snapshot_once)
    }

    fn snapshot_once(&mut self) -> Result<Snapshot> {
        self.socket.set_read_timeout(Some(self.patience.io))?;
        let id = self.begin(method::STATE_SNAPSHOT, json!({}))?;
        let mut assembler = SnapshotAssembler::default();
        loop {
            let response = self.read()?;
            if response["id"] == id {
                return Ok(assembler.finish(result(response)?)?);
            }
            if response["method"] == event::STATE_SNAPSHOT_PART {
                let part: StateSnapshotPartEvent =
                    serde_json::from_value(response["params"].clone())?;
                assembler.push(part)?;
            }
        }
    }
}

/// Whether `method` is sent again after `error`. A message that had no answer in `MESSAGE_TIMEOUT`
/// is not: each new wait would be as long.
fn may_ask_again(method: &str, error: &Error) -> bool {
    let timed_out = matches!(
        error.io_kind(),
        Some(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
    );
    method != method::HELLO && !(method == method::AGENT_MESSAGE && timed_out) && retryable(error)
}

fn retryable(error: &Error) -> bool {
    // `UnexpectedFrame` is also an engine that closed the connection between two frames.
    matches!(error, Error::UnexpectedFrame)
        || matches!(
            error.io_kind(),
            Some(
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NotConnected
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::WouldBlock
            )
        )
}

fn result<T: DeserializeOwned>(response: Value) -> Result<T> {
    if let Some(error) = response.get("error") {
        return Err(Error::Remote(serde_json::from_value(error.clone())?));
    }
    Ok(serde_json::from_value(
        response
            .get("result")
            .ok_or(Error::ResponseMissingResult)?
            .clone(),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_platform::{local::Listener, testing::scratch_dir};
    use soyeht_protocol::{PaneCloseResult, limits::PROTOCOL_VERSION};
    use std::thread;

    fn accept(listener: &Listener) -> Stream {
        let mut stream = listener.accept().unwrap();
        write_json(
            &mut stream,
            &json!({
                "jsonrpc": "2.0",
                "method": "auth.challenge",
                "params": {"nonce": "AAAA", "engineId": "engine"}
            }),
        )
        .unwrap();
        let hello: Value = read_json(&mut stream).unwrap().unwrap();
        write_json(
            &mut stream,
            &json!({
                "jsonrpc": "2.0",
                "id": hello["id"],
                "result": {
                    "engineVersion": "0",
                    "protocolVersion": PROTOCOL_VERSION,
                    "connectionId": "c",
                    "role": "human_local",
                    "capabilities": [],
                    "dbId": "d"
                }
            }),
        )
        .unwrap();
        stream
    }

    #[test]
    fn a_message_without_an_answer_in_its_time_is_not_sent_again() {
        let slow = Error::Io(io::Error::from(io::ErrorKind::TimedOut));
        assert!(!may_ask_again(method::AGENT_MESSAGE, &slow));
        assert!(may_ask_again(method::PANE_CLOSE, &slow));
        let closed = Error::UnexpectedFrame;
        assert!(may_ask_again(method::AGENT_MESSAGE, &closed));
        assert!(!may_ask_again(method::HELLO, &closed));
    }

    #[test]
    fn an_engine_that_closes_the_connection_is_asked_again() {
        let dir = scratch_dir("cli-eof");
        let listener = Listener::bind(&dir.join(ENGINE_SOCKET)).unwrap();
        let server = thread::spawn(move || {
            let mut first = accept(&listener);
            let close1: Value = read_json(&mut first).unwrap().unwrap();
            assert_eq!(close1["method"], method::PANE_CLOSE);
            drop(first);

            let mut second = accept(&listener);
            let close2: Value = read_json(&mut second).unwrap().unwrap();
            assert_eq!(close2["params"], close1["params"]);
            write_json(
                &mut second,
                &json!({"jsonrpc":"2.0","id":close2["id"],"result":{"paneId":"p1"}}),
            )
            .unwrap();
            let snap1: Value = read_json(&mut second).unwrap().unwrap();
            assert_eq!(snap1["method"], method::STATE_SNAPSHOT);
            drop(second);

            let mut third = accept(&listener);
            let snap2: Value = read_json(&mut third).unwrap().unwrap();
            assert_eq!(snap2["method"], method::STATE_SNAPSHOT);
            write_json(
                &mut third,
                &json!({
                    "jsonrpc": "2.0",
                    "id": snap2["id"],
                    "error": {
                        "code": -32000,
                        "message": "after-eof",
                        "data": {"kind": "internal_error"}
                    }
                }),
            )
            .unwrap();
        });

        let mut client = Client::connect(&dir).unwrap();
        assert_eq!(client.reply_timeout(method::AGENT_MESSAGE), MESSAGE_TIMEOUT);
        assert_eq!(client.reply_timeout(method::PANE_CLOSE), COMMAND.io);
        let closed: PaneCloseResult = client
            .request(
                method::PANE_CLOSE,
                json!({"paneId": "p1", "idempotencyKey": "k1"}),
            )
            .unwrap();
        assert_eq!(closed.pane_id, "p1");

        let snap = client.snapshot().unwrap_err();
        assert!(
            matches!(snap, Error::Remote(ref remote) if remote.message == "after-eof"),
            "{snap:?}"
        );

        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
