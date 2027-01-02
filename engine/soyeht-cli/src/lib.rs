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
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
/// Engine budgets for harness preparation and git worktree/review operations.
const HARNESS_TIMEOUT: Duration = Duration::from_secs(30);
const WORKTREE_TIMEOUT: Duration = Duration::from_secs(300);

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

    /// [`Client::connect_bound`] for `__session-hook`. A session bind retries once within
    /// `HOOK_DEADLINE` so an engine that is restarting is not missed.
    pub fn connect_session_hook(directory: &Path, binding: &str, bind: bool) -> Result<Self> {
        if !bind {
            return Self::connect_as(directory, Some(binding), "soyeht-cli", SESSION_HOOK);
        }
        let deadline = Instant::now() + handshake::HOOK_DEADLINE;
        match Self::connect_as(directory, Some(binding), "soyeht-cli", SESSION_BIND) {
            Err(error) if retryable(&error) => {
                let pause = Duration::from_millis(500);
                if deadline.saturating_duration_since(Instant::now()) <= pause {
                    return Err(error);
                }
                std::thread::sleep(pause);
                Self::connect_as(directory, Some(binding), "soyeht-cli", SESSION_BIND)
            }
            other => other,
        }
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

    fn read_before(&mut self, deadline: Instant) -> Result<Value> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Io(io::Error::from(io::ErrorKind::TimedOut)));
        }
        self.socket.set_read_timeout(Some(left))?;
        self.read()
    }

    fn reply_timeout(&self, method: &str) -> Duration {
        long_reply_timeout(method).unwrap_or(self.patience.io)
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
        let deadline = Instant::now() + self.reply_timeout(method);
        let id = self.begin(method, params)?;
        loop {
            let response = self.read_before(deadline)?;
            if response["id"] == id {
                return result(response);
            }
        }
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        self.with_retry(retryable, Self::snapshot_once)
    }

    fn snapshot_once(&mut self) -> Result<Snapshot> {
        let deadline = Instant::now() + self.patience.io;
        let id = self.begin(method::STATE_SNAPSHOT, json!({}))?;
        let mut assembler = SnapshotAssembler::default();
        loop {
            let response = self.read_before(deadline)?;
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

/// Reply timeout for engine requests whose own budget exceeds `COMMAND.io`.
fn long_reply_timeout(method: &str) -> Option<Duration> {
    match method {
        method::AGENT_MESSAGE => Some(MESSAGE_TIMEOUT),
        method::PANE_CREATE => Some(HARNESS_TIMEOUT + COMMAND.io),
        method::TASK_CREATE | method::TASK_DISPATCH | method::TASK_REQUEST_REVIEW => {
            Some(HARNESS_TIMEOUT + WORKTREE_TIMEOUT + COMMAND.io)
        }
        _ => None,
    }
}

/// Writes `line` and a newline to standard output without `println!`. A closed pipe returns
/// `Ok(false)`, and the command ends quietly with its own status; any other write error is
/// returned.
pub fn write_line(line: &str) -> io::Result<bool> {
    write_line_to(io::stdout().lock(), line)
}

fn write_line_to(mut writer: impl Write, line: &str) -> io::Result<bool> {
    let result = writer
        .write_all(line.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush());
    match result {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error),
    }
}

/// Writes `error`'s report to standard error without panicking on a closed pipe.
pub fn report_error(error: &Error) {
    report_error_to(io::stderr().lock(), error);
}

fn report_error_to(writer: impl Write, error: &Error) {
    // ignored: the command is already exiting with a failure status.
    let _ = write_line_to(writer, &error.report().to_string());
}

/// Whether `method` is sent again after `error`. Long-budget requests that timed out are not
/// retried: each new wait would be as long and the engine may already be finishing the first.
fn may_ask_again(method: &str, error: &Error) -> bool {
    let timed_out = matches!(
        error.io_kind(),
        Some(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
    );
    method != method::HELLO
        && !(long_reply_timeout(method).is_some() && timed_out)
        && retryable(error)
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

    struct FailingWriter(io::ErrorKind);

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hook_and_cli_write_line_ignores_broken_pipe_and_reports_other_errors() {
        let mut out = Vec::new();
        assert!(write_line_to(&mut out, "ok").unwrap());
        assert_eq!(out, b"ok\n");
        assert!(!write_line_to(FailingWriter(io::ErrorKind::BrokenPipe), "ok").unwrap());
        let error =
            write_line_to(FailingWriter(io::ErrorKind::PermissionDenied), "ok").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);

        let mut err_out = Vec::new();
        let failed = Error::MissingArgument;
        report_error_to(&mut err_out, &failed);
        assert_eq!(err_out, format!("{}\n", failed.report()).as_bytes());
        report_error_to(FailingWriter(io::ErrorKind::BrokenPipe), &failed);
        report_error_to(FailingWriter(io::ErrorKind::PermissionDenied), &failed);
    }

    #[test]
    fn a_message_without_an_answer_in_its_time_is_not_sent_again() {
        let slow = Error::Io(io::Error::from(io::ErrorKind::TimedOut));
        let closed = Error::UnexpectedFrame;
        for long in [
            method::AGENT_MESSAGE,
            method::PANE_CREATE,
            method::TASK_CREATE,
            method::TASK_DISPATCH,
            method::TASK_REQUEST_REVIEW,
        ] {
            assert!(!may_ask_again(long, &slow), "{long}");
            assert!(may_ask_again(long, &closed), "{long}");
        }
        assert!(may_ask_again(method::PANE_CLOSE, &slow));
        assert!(!may_ask_again(method::HELLO, &closed));
        assert_eq!(
            long_reply_timeout(method::PANE_CREATE),
            Some(Duration::from_secs(40))
        );
        for task in [
            method::TASK_CREATE,
            method::TASK_DISPATCH,
            method::TASK_REQUEST_REVIEW,
        ] {
            assert_eq!(long_reply_timeout(task), Some(Duration::from_secs(340)));
        }
    }

    #[test]
    fn events_do_not_lengthen_cli_request_or_snapshot_deadline() {
        let dir = scratch_dir("cli-events");
        let listener = Listener::bind(&dir.join(ENGINE_SOCKET)).unwrap();
        let server = thread::spawn(move || {
            let event = json!({"jsonrpc":"2.0","method":"pane.updated","params":{}});
            for _ in 0..2 {
                let mut stream = accept(&listener);
                let req: Value = read_json(&mut stream).unwrap().unwrap();
                for _ in 0..40 {
                    if write_json(&mut stream, &event).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                // ignored: the client closes after its deadline
                let _ = write_json(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","id":req["id"],"result":{}}),
                );
            }
        });

        let short_client = || {
            let mut client = Client::connect(&dir).unwrap();
            client.patience = Patience {
                io: Duration::from_millis(150),
                attempts: 1,
            };
            client
        };
        let is_timeout = |err: Error| {
            matches!(
                err.io_kind(),
                Some(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
            )
        };
        let err = short_client()
            .request::<Value>(method::ENGINE_STATUS, json!({}))
            .unwrap_err();
        assert!(is_timeout(err));
        let err = short_client().snapshot().unwrap_err();
        assert!(is_timeout(err));

        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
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
