use crate::{Error, Result};
use serde_json::{Value, json};
use soyeht_platform::local::{Stream, connect};
use soyeht_protocol::{
    AttachmentRef, Role, Welcome,
    attachment::AttachmentAssembler,
    frame::{Frame, read_json, write_json},
    handshake, limits, method, web,
};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub trait EnginePort {
    fn role(&self) -> &Role;
    fn request(&mut self, method: &str, params: Value) -> Result<Value>;
    fn request_with_attachment(&mut self, method: &str, params: Value) -> Result<EngineResponse> {
        self.request(method, params)
            .map(EngineResponse::without_attachment)
    }
}

/// What a server started outside a Soyeht pane has in place of a connection: nothing, and its
/// scope offers no tool that would ask.
pub struct Detached(pub(crate) Role);

impl EnginePort for Detached {
    fn role(&self) -> &Role {
        &self.0
    }

    fn request(&mut self, _method: &str, _params: Value) -> Result<Value> {
        Err(Error::ToolForbidden("any tool"))
    }
}

pub struct EngineAttachment {
    pub reference: AttachmentRef,
    pub bytes: Vec<u8>,
}

pub struct EngineResponse {
    pub value: Value,
    pub attachment: Option<EngineAttachment>,
}

impl EngineResponse {
    fn without_attachment(value: Value) -> Self {
        Self {
            value,
            attachment: None,
        }
    }
}

pub struct Client {
    socket_path: PathBuf,
    binding: String,
    socket: Stream,
    /// The connection cannot be used again: the next request dials another.
    lost: bool,
    next_id: u64,
    role: Role,
}

impl Client {
    /// Dials the engine, and waits for one that is starting again: a harness starts this server once,
    /// and would have no tool for its whole session.
    pub fn connect(socket: &Path, binding: &str) -> Result<Self> {
        Self::dial_after(&RECONNECT_DELAYS_MS[..STARTING_DELAYS], socket, binding)
    }

    fn dial_after(delays: &[u64], socket: &Path, binding: &str) -> Result<Self> {
        let mut attempt = Self::dial(socket, binding);
        for &delay in delays {
            if !attempt.as_ref().is_err_and(reconnectable) {
                break;
            }
            std::thread::sleep(Duration::from_millis(delay));
            attempt = Self::dial(socket, binding);
        }
        attempt
    }

    fn dial(socket: &Path, binding: &str) -> Result<Self> {
        let mut client = Self {
            socket_path: socket.to_owned(),
            binding: binding.to_owned(),
            socket: open(socket)?,
            lost: false,
            next_id: 0,
            role: Role::Agent,
        };
        client.handshake()?;
        Ok(client)
    }

    fn handshake(&mut self) -> Result<()> {
        handshake::expect_challenge(&self.read()?)?;
        let hello = serde_json::to_value(handshake::hello(
            "soyeht-mcp",
            env!("CARGO_PKG_VERSION"),
            Some(&self.binding),
        ))?;
        let welcome: Welcome = self.request_typed(method::HELLO, hello)?;
        handshake::expect_welcome(&welcome, true)?;
        self.role = welcome.role;
        Ok(())
    }

    fn reconnect(&mut self) -> Result<()> {
        self.lost = true;
        *self = Self::dial_after(&RECONNECT_DELAYS_MS, &self.socket_path, &self.binding)?;
        Ok(())
    }

    fn read(&mut self) -> Result<Value> {
        read_json(&mut self.socket)?.ok_or(Error::UnexpectedFrame)
    }

    fn request_typed<T: serde::de::DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<T> {
        let value = self.request_value(method, params)?;
        Ok(serde_json::from_value(value)?)
    }

    fn request_value(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request_response(method, params)
            .map(|response| response.value)
    }

    fn request_response(&mut self, method: &str, params: Value) -> Result<EngineResponse> {
        self.request_within(reply_timeout(method), method, params)
    }

    fn request_within(
        &mut self,
        timeout: Duration,
        method: &str,
        params: Value,
    ) -> Result<EngineResponse> {
        let deadline = Instant::now() + timeout;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(Error::RequestIdExhausted)?;
        let id = self.next_id;
        write_json(
            &mut self.socket,
            &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )
        .map_err(timeout_or_protocol)?;
        let mut attachment = AttachmentAssembler::new(limits::WEB_SCREENSHOT_BYTES)?;
        loop {
            // The events that come meanwhile do not start the wait anew.
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::TimedOut);
            }
            match self.socket.set_read_timeout(Some(left)) {
                // macOS refuses it on a connection the engine has closed. What the engine sent
                // before that can still be read, and no read waits then.
                Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
                result => result?,
            }
            let response: Value = match Frame::read_from(&mut self.socket)
                .map_err(timeout_or_protocol)?
                .ok_or(Error::UnexpectedFrame)?
            {
                Frame::Attachment { header, bytes } => {
                    attachment.push(header, &bytes)?;
                    continue;
                }
                Frame::Json(bytes) => serde_json::from_slice(&bytes)?,
                Frame::Terminal { .. } => return Err(Error::UnexpectedFrame),
            };
            if response["id"] != id {
                continue;
            }
            if let Some(error) = response.get("error") {
                if attachment.is_pending() {
                    return Err(Error::UnexpectedFrame);
                }
                return Err(Error::Remote(serde_json::from_value(error.clone())?));
            }
            let value = response
                .get("result")
                .cloned()
                .ok_or(Error::ResponseMissingResult)?;
            let reference = response_attachment(method, &value)?;
            let completed = match reference {
                Some(reference) => Some(EngineAttachment {
                    bytes: attachment.commit(&reference)?,
                    reference,
                }),
                None if attachment.is_pending() => return Err(Error::UnexpectedFrame),
                None => None,
            };
            return Ok(EngineResponse {
                value,
                attachment: completed,
            });
        }
    }
}

fn response_attachment(method: &str, value: &Value) -> Result<Option<AttachmentRef>> {
    let field = match method {
        method::WEB_SCREENSHOT | method::WEB_READ => Some("image"),
        method::WEB_SNAPSHOT => Some("screenshot"),
        _ => None,
    };
    let reference: Option<AttachmentRef> = field
        .and_then(|field| value.get(field))
        .map(|value| serde_json::from_value(value.clone()).map_err(Error::from))
        .transpose()?;
    if matches!(method, method::WEB_SCREENSHOT | method::WEB_READ) && reference.is_none() {
        return Err(Error::ResponseMissingAttachment);
    }
    if let Some(reference) = &reference
        && (reference.mime_type != "image/png" || reference.name != "screenshot.png")
    {
        return Err(Error::UnexpectedFrame);
    }
    Ok(reference)
}

impl EnginePort for Client {
    fn role(&self) -> &Role {
        &self.role
    }

    fn request_with_attachment(&mut self, method: &str, params: Value) -> Result<EngineResponse> {
        if self.lost {
            self.reconnect()?;
        }
        let result = match self.request_response(method, params.clone()) {
            Err(error) if reconnectable(&error) => {
                self.reconnect()?;
                self.request_response(method, params)
            }
            result => result,
        };
        // Any other error can leave part of an answer unread, and what follows on that connection
        // would be read as the start of another.
        self.lost = !matches!(result, Ok(_) | Err(Error::Remote(_)));
        result
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request_with_attachment(method, params)
            .map(|response| response.value)
    }
}

/// How long the engine may take to answer. A web command runs in the pane's host, which
/// can take as long as the longest wait it accepts (a read of a long page, a navigation),
/// so the answer is waited for that long and a little more. The list of the panes and a message wait
/// for a read of what every terminal runs: one given up too early is sent again, as another.
fn reply_timeout(method: &str) -> Duration {
    if web::waits_for_host(method) {
        Duration::from_millis(limits::WEB_WAIT_TIMEOUT_MS as u64) + REPLY_TIMEOUT
    } else if matches!(method, method::AGENT_LIST | method::AGENT_MESSAGE) {
        TERMINALS_READ_TIMEOUT
    } else {
        REPLY_TIMEOUT
    }
}

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// More than the engine gives the read of who asks (5 s) and that of the terminals (20 s) together.
const TERMINALS_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// The waits between two dials of a lost engine, some twelve seconds in all: an engine that starts
/// again as its new version (ADR 0130) may first copy and migrate its database.
const RECONNECT_DELAYS_MS: [u64; 10] = [100, 200, 400, 800, 1000, 2000, 2000, 2000, 2000, 2000];
/// How many of them a server that starts takes, eight and a half seconds: some harnesses give a
/// server ten to answer.
const STARTING_DELAYS: usize = 8;

fn open(socket: &Path) -> Result<Stream> {
    let stream = connect(socket)?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    Ok(stream)
}

fn is_timeout(error: &Error) -> bool {
    matches!(
        error.io_kind(),
        Some(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
    )
}

fn timeout_or_protocol(error: soyeht_protocol::Error) -> Error {
    let error = Error::from(error);
    if is_timeout(&error) {
        Error::TimedOut
    } else {
        error
    }
}

fn reconnectable(error: &Error) -> bool {
    !is_timeout(error)
        && matches!(
            error,
            Error::Io(_) | Error::Protocol(soyeht_protocol::Error::Io(_)) | Error::UnexpectedFrame
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_platform::local::Listener;
    use soyeht_protocol::{
        attachment::attachment_header,
        frame::{Frame, read_json, write_json},
        profile::ENGINE_SOCKET,
    };
    use std::thread;

    /// Where the endpoints of these tests live. A Unix socket path is short-limited, and the
    /// temporary folder of macOS is too long for one.
    fn scratch() -> PathBuf {
        if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        }
    }

    #[test]
    fn a_web_command_is_waited_for_as_long_as_a_wait_it_accepts() {
        assert!(reply_timeout(method::WEB_READ) > Duration::from_millis(60_000));
        assert!(reply_timeout(method::WEB_NAVIGATE) > Duration::from_millis(60_000));
        assert!(reply_timeout(method::WEB_OPEN) > Duration::from_millis(60_000));
        assert_eq!(reply_timeout(method::WEB_CLOSE), Duration::from_secs(10));
        assert_eq!(reply_timeout("task.next"), Duration::from_secs(10));
    }

    #[test]
    fn a_message_is_waited_for_as_long_as_the_engine_reads_the_terminals() {
        for method in [method::AGENT_LIST, method::AGENT_MESSAGE] {
            assert!(reply_timeout(method) > Duration::from_secs(5 + 20));
        }
    }

    #[test]
    fn a_server_started_while_the_engine_starts_again_waits_for_it() {
        let (directory, socket, listener) = bind_temp_socket("mcp-early");
        drop(listener);
        let rebind = socket.clone();
        let server = thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            let listener = Listener::bind(&rebind).unwrap();
            drop(accept_client(&listener));
        });
        let client = Client::connect(&socket, "secret").unwrap();
        assert_eq!(client.role(), &Role::Agent);
        finish(server, &directory);
    }

    #[test]
    fn events_do_not_lengthen_the_wait_for_an_answer() {
        let (directory, socket, listener) = bind_temp_socket("mcp-events");
        let server = thread::spawn(move || {
            let mut stream = accept_client(&listener);
            let event = json!({"jsonrpc":"2.0","method":"pane.updated","params":{}});
            for _ in 0..200 {
                if write_json(&mut stream, &event).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            panic!("the request still waited after its deadline");
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let waited = client.request_within(Duration::from_millis(200), "task.next", json!({}));
        assert!(matches!(waited, Err(Error::TimedOut)));
        drop(client);
        finish(server, &directory);
    }

    #[test]
    fn framed_engine_connection_proves_the_binding_and_preserves_remote_errors() {
        let (directory, socket, listener) = bind_temp_socket("mcp");
        let server = thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            write_json(&mut stream, &json!({"jsonrpc":"2.0","method":"auth.challenge","params":{"eventId":"0","at":"now","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","engineId":"engine"}})).unwrap();
            let hello: Value = read_json(&mut stream).unwrap().unwrap();
            assert_eq!(hello["params"]["binding"], "secret");
            let id = hello["id"].clone();
            write_json(&mut stream, &json!({"jsonrpc":"2.0","id":id,"result":{"engineVersion":"1","protocolVersion":1,"connectionId":"c","role":"agent","capabilities":[],"dbId":"engine"}})).unwrap();
            let call: Value = read_json(&mut stream).unwrap().unwrap();
            assert_eq!(call["method"], "task.next");
            let id = call["id"].clone();
            write_json(&mut stream, &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32010,"message":"stale","data":{"kind":"stale_attempt"}}})).unwrap();
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        assert_eq!(client.role(), &Role::Agent);
        let error = client.request("task.next", json!({})).unwrap_err();
        assert!(
            matches!(error, Error::Remote(error) if error.data.kind == soyeht_protocol::ErrorKind::StaleAttempt)
        );
        finish(server, &directory);
    }

    #[test]
    fn a_broken_answer_is_not_read_as_the_start_of_the_next() {
        let (directory, socket, listener) = bind_temp_socket("mcp-desync");
        let server = thread::spawn(move || {
            let mut broken = accept_client(&listener);
            let request: Value = read_json(&mut broken).unwrap().unwrap();
            let never_sent = "00112233-4455-4677-8899-aabbccddeeff";
            answer_image(&mut broken, &request["id"], never_sent);
            answer_a_list_on_a_new_connection(&listener);
            drop(broken);
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let error = client
            .request_with_attachment(method::WEB_SCREENSHOT, json!({"paneId":"web"}))
            .err()
            .unwrap();
        assert!(matches!(error, Error::Protocol(_)), "{error}");
        assert!(client.lost);
        ask_for_a_list(client, server, &directory);
    }

    #[test]
    fn request_reconnects_after_engine_restart_and_reuses_idempotency_key() {
        let (directory, socket, listener) = bind_temp_socket("mcp-restart");
        let server = thread::spawn(move || {
            let mut first = accept_client(&listener);
            let original: Value = read_json(&mut first).unwrap().unwrap();
            assert_eq!(original["method"], "task.next");
            drop(first);

            let mut second = accept_client(&listener);
            let repeated: Value = read_json(&mut second).unwrap().unwrap();
            assert_eq!(repeated["method"], original["method"]);
            assert_eq!(repeated["params"], original["params"]);
            let id = repeated["id"].clone();
            answer(&mut second, &id, &json!({"empty":true}));
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let result = client
            .request(
                "task.next",
                json!({"idempotencyKey":"same-key","paneId":"pane"}),
            )
            .unwrap();
        assert_eq!(result, json!({"empty":true}));
        finish(server, &directory);
    }

    #[test]
    fn screenshot_bytes_are_committed_only_by_the_matching_response_reference() {
        let (directory, socket, listener) = bind_temp_socket("mcp-image");
        let server = thread::spawn(move || {
            let mut stream = accept_client(&listener);
            let request: Value = read_json(&mut stream).unwrap().unwrap();
            let id = request["id"].clone();
            let attachment_id = "00112233-4455-4677-8899-aabbccddeeff";
            Frame::Attachment {
                header: attachment_header(attachment_id).unwrap(),
                bytes: b"png-bytes".to_vec(),
            }
            .write_to(&mut stream)
            .unwrap();
            answer_image(&mut stream, &id, attachment_id);
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let response = client
            .request_with_attachment("web.screenshot", json!({"paneId":"web"}))
            .unwrap();
        let attachment = response.attachment.unwrap();
        assert_eq!(attachment.bytes, b"png-bytes");
        assert_eq!(attachment.reference.mime_type, "image/png");
        finish(server, &directory);
    }

    #[test]
    fn mcp_non_matching_frame_between_attachment_chunks_and_answer_is_skipped() {
        let (directory, socket, listener) = bind_temp_socket("mcp-interleaved");
        let server = thread::spawn(move || {
            let mut stream = accept_client(&listener);
            let request: Value = read_json(&mut stream).unwrap().unwrap();
            let attachment_id = "00112233-4455-4677-8899-aabbccddeeff";
            let header = attachment_header(attachment_id).unwrap();
            for chunk in [&b"png-"[..], &b"bytes"[..]] {
                Frame::Attachment {
                    header,
                    bytes: chunk.to_vec(),
                }
                .write_to(&mut stream)
                .unwrap();
                write_json(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","method":soyeht_protocol::event::PANE_UPDATED,"params":{}}),
                )
                .unwrap();
            }
            answer_image(&mut stream, &request["id"], attachment_id);
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let response = client
            .request_with_attachment(method::WEB_SCREENSHOT, json!({"paneId":"web"}))
            .unwrap();
        assert_eq!(response.attachment.unwrap().bytes, b"png-bytes");
        finish(server, &directory);
    }

    #[test]
    fn mcp_reconnect_waits_for_a_restarting_engine_socket() {
        let (directory, socket, listener) = bind_temp_socket("mcp-backoff");
        let rebind = socket.clone();
        let server = thread::spawn(move || {
            let mut first = accept_client(&listener);
            let original: Value = read_json(&mut first).unwrap().unwrap();
            drop(first);
            drop(listener);
            thread::sleep(Duration::from_millis(250));
            let listener = Listener::bind(&rebind).unwrap();
            let mut second = accept_client(&listener);
            let repeated: Value = read_json(&mut second).unwrap().unwrap();
            assert_eq!(repeated["params"], original["params"]);
            answer(&mut second, &repeated["id"], &json!({"empty":true}));
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let result = client
            .request(method::TASK_NEXT, json!({"idempotencyKey":"k"}))
            .unwrap();
        assert_eq!(result, json!({"empty":true}));
        finish(server, &directory);
    }

    #[test]
    fn mcp_timed_out_call_is_not_retried_and_the_next_dials_again() {
        let (directory, socket, listener) = bind_temp_socket("mcp-timeout");
        let server = thread::spawn(move || {
            let mut stream = accept_client(&listener);
            let _request: Value = read_json(&mut stream).unwrap().unwrap();
            answer_a_list_on_a_new_connection(&listener);
        });
        let mut client = Client::connect(&socket, "secret").unwrap();
        let error = client.request(method::TASK_NEXT, json!({})).unwrap_err();
        assert!(matches!(error, Error::TimedOut), "{error}");
        let text = error.to_string();
        assert!(
            text.contains("took too long") && text.contains("may still have an effect"),
            "{text}"
        );
        ask_for_a_list(client, server, &directory);
    }

    #[test]
    fn protocol_mismatch_is_not_retried() {
        let (directory, socket, listener) = bind_temp_socket("mcp-proto");
        let server = thread::spawn(move || {
            drop(accept_client_version(
                &listener,
                soyeht_protocol::limits::PROTOCOL_VERSION + 1,
            ));
        });
        let error = Client::dial_after(&[10, 10], &socket, "secret")
            .err()
            .unwrap();
        assert!(
            matches!(
                error,
                Error::Protocol(soyeht_protocol::Error::UnsupportedProtocolVersion)
            ),
            "{error}"
        );
        assert!(!reconnectable(&error));
        let io = io::Error::new(io::ErrorKind::BrokenPipe, "eof");
        let io_error = Error::Protocol(soyeht_protocol::Error::Io(io));
        assert!(reconnectable(&io_error));
        finish(server, &directory);
    }

    fn bind_temp_socket(prefix: &str) -> (PathBuf, PathBuf, Listener) {
        let directory = scratch().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let socket = directory.join(ENGINE_SOCKET);
        let listener = Listener::bind(&socket).unwrap();
        (directory, socket, listener)
    }

    fn answer_a_list_on_a_new_connection(listener: &Listener) {
        let mut second = accept_client(listener);
        let next: Value = read_json(&mut second).unwrap().unwrap();
        assert_eq!(next["method"], method::TASK_LIST);
        answer(&mut second, &next["id"], &json!({"tasks":[]}));
    }

    fn ask_for_a_list(mut client: Client, server: thread::JoinHandle<()>, directory: &Path) {
        let next = client.request(method::TASK_LIST, json!({})).unwrap();
        assert_eq!(next, json!({"tasks":[]}));
        finish(server, directory);
    }

    fn finish(server: thread::JoinHandle<()>, directory: &Path) {
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn answer(stream: &mut Stream, id: &Value, result: &Value) {
        write_json(stream, &json!({"jsonrpc":"2.0","id":id,"result":result})).unwrap();
    }

    fn answer_image(stream: &mut Stream, id: &Value, attachment_id: &str) {
        let image = json!({
            "attachmentId":attachment_id,"mimeType":"image/png","name":"screenshot.png","bytes":"9"
        });
        answer(stream, id, &json!({"paneId":"web","image":image}));
    }

    fn accept_client(listener: &Listener) -> Stream {
        accept_client_version(listener, 1)
    }

    fn accept_client_version(listener: &Listener, protocol_version: u32) -> Stream {
        let mut stream = listener.accept().unwrap();
        write_json(
            &mut stream,
            &json!({
                "jsonrpc":"2.0",
                "method":"auth.challenge",
                "params":{
                    "eventId":"0",
                    "at":"now",
                    "nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                    "engineId":"engine"
                }
            }),
        )
        .unwrap();
        let hello: Value = read_json(&mut stream).unwrap().unwrap();
        assert_eq!(hello["method"], "hello");
        assert_eq!(hello["params"]["binding"], "secret");
        let id = hello["id"].clone();
        write_json(
            &mut stream,
            &json!({
                "jsonrpc":"2.0",
                "id":id,
                "result":{
                    "engineVersion":"1",
                    "protocolVersion":protocol_version,
                    "connectionId":"c",
                    "role":"agent",
                    "capabilities":[],
                    "dbId":"engine"
                }
            }),
        )
        .unwrap();
        stream
    }
}
