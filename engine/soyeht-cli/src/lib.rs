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
    fn begin(&mut self, method: &str, params: Value) -> Result<u64> {
        soyeht_protocol::validate::parameters(method, &params)?;
        self.next = self.next.checked_add(1).ok_or(Error::RequestIdExhausted)?;
        write_json(
            &mut self.socket,
            &json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params}),
        )?;
        Ok(self.next)
    }
    pub fn request<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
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
                    Err(error) if attempt + 1 < attempts && retryable(&error) => continue,
                    Err(error) => return Err(error),
                }
            }
            let result = self.request_once(method, params.clone());
            match result {
                Err(error)
                    if method != method::HELLO && attempt + 1 < attempts && retryable(&error) =>
                {
                    reconnect = true
                }
                result => return result,
            }
        }
        Err(Error::AttemptsExhausted)
    }

    fn request_once<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
        let id = self.begin(method, params)?;
        loop {
            let response = self.read()?;
            if response["id"] == id {
                return result(response);
            }
        }
    }
    pub fn snapshot(&mut self) -> Result<Snapshot> {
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

fn retryable(error: &Error) -> bool {
    matches!(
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
