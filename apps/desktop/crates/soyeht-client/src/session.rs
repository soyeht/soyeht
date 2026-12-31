//! One connection to the engine: the greeting, the handshake, and the reader thread that
//! routes everything the engine sends.

use crate::{
    Error, Result,
    device::Credential,
    event::Event,
    r#move::Inbox,
    response_attachments::ResponseAttachments,
    rpc::{Answer, Kind, Rpc},
    snapshot::Snapshot,
    streams::TerminalStreams,
    transport::Link,
    web_host::Host,
};
use serde_json::Value;
use soyeht_protocol::{
    AttachmentRef, AuthChallengeEvent, ClientCapability, EngineMachine, EventName,
    EventsSubscribeParams, HelloParams, MachineSystem, PaneClosedEvent, Request, RpcError,
    StateSnapshotParams, StateSnapshotResult, StreamInfo, WebCommandParams, Welcome,
    attachment::attachment_header, client_policy, frame::Frame, handshake, method,
    snapshot::SnapshotAssembler,
};
use std::{
    io::Read,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The engine must greet within the contract's time, as on the Mac client.
const GREETING_DEADLINE: Duration = Duration::from_millis(client_policy::GREETING_TIMEOUT_MS);

pub type EventSink = async_channel::Sender<Event>;
type EarlyCommands = Arc<Mutex<Option<Vec<(Value, Value)>>>>;
/// How many `web.command` requests wait for the welcome to be accepted. The other end is not
/// known to be the engine yet, so it cannot make this grow.
const EARLY_COMMANDS: usize = 8;

pub struct Session {
    pub rpc: Arc<Rpc>,
    assembly: Arc<Mutex<SnapshotAssembler>>,
    cursor: Arc<AtomicU64>,
    reader: JoinHandle<Error>,
    /// This connection answers `web.command` when present, and says so in `hello`.
    host: Option<Arc<Host>>,
    /// The engine's greeting, which a device signs in `hello`.
    challenge: AuthChallengeEvent,
    /// The welcome was accepted (for a device, its proof and role too). Until then the reader
    /// answers the requests, keeps `web.command` requests for [`Session::accept`], and drops
    /// everything else the other end sends, so a server that has not proved itself cannot put
    /// state in the replica.
    accepted: Arc<AtomicBool>,
    /// `web.command` requests that arrived after `welcome` was written and before
    /// [`Session::accept`] ran. `None` once accepted.
    early_commands: EarlyCommands,
    /// The welcome said the engine runs on a Mac. A Mac reached by `ssh` is the one machine whose
    /// refusals for the role are the signed app's decision (contract 22, section 3).
    on_a_mac: AtomicBool,
    /// What the engine called its machine in `welcome`, when it did.
    machine: Mutex<Option<EngineMachine>>,
}

impl Session {
    /// Waits for the engine's greeting and starts routing its frames into `events`. A `host`
    /// answers the engine's `web.command` requests; `handshake` then claims the web host role. The
    /// `move.updated` events the connection receives are also put in `moves`, which the carrier of
    /// a move reads (contract 26, section 10.1).
    pub fn open(
        link: Link,
        events: EventSink,
        host: Option<Arc<Host>>,
        moves: Arc<Inbox>,
    ) -> Result<Self> {
        let Link {
            mut reader,
            writer,
            close,
        } = link;
        let (greeted, deadline) = mpsc::channel::<()>();
        let watchdog = Arc::clone(&close);
        std::thread::spawn(move || {
            if deadline.recv_timeout(GREETING_DEADLINE) == Err(mpsc::RecvTimeoutError::Timeout) {
                watchdog();
            }
        });
        let greeting = read_greeting(&mut reader);
        // Dropping the sender ends the watchdog, greeted or not.
        drop(greeted);
        let challenge = greeting?;

        let rpc = Arc::new(Rpc::new(writer, close, 1));
        let assembly = Arc::new(Mutex::new(SnapshotAssembler::default()));
        let cursor = Arc::new(AtomicU64::new(0));
        let accepted = Arc::new(AtomicBool::new(false));
        let early_commands = Arc::new(Mutex::new(Some(Vec::new())));
        let routing = Router {
            accepted: Arc::clone(&accepted),
            early_commands: Arc::clone(&early_commands),
            rpc: Arc::clone(&rpc),
            assembly: Arc::clone(&assembly),
            cursor: Arc::clone(&cursor),
            events,
            streams: TerminalStreams::default(),
            attachments: ResponseAttachments::default(),
            host: host.clone(),
            moves,
        };
        let thread = std::thread::spawn(move || routing.run(reader));
        Ok(Self {
            rpc,
            assembly,
            cursor,
            reader: thread,
            host,
            challenge,
            accepted,
            early_commands,
            on_a_mac: AtomicBool::new(false),
            machine: Mutex::new(None),
        })
    }

    /// Whether the accepted welcome named a Mac.
    pub(crate) fn on_a_mac(&self) -> bool {
        self.on_a_mac.load(Ordering::Relaxed)
    }

    /// The engine id of the greeting: what the engine says it is, which a client checks and never
    /// keeps anything under (contract 22, section 3).
    pub fn engine_id(&self) -> &str {
        &self.challenge.engine_id
    }

    /// The machine the engine named in `welcome`, once the handshake has passed.
    pub fn machine(&self) -> Option<EngineMachine> {
        self.machine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `hello`, then the full state. Afterwards [`Session::subscribe_events`] starts the feed.
    pub fn handshake(&self, client: &str) -> Result<Snapshot> {
        let mut hello = handshake::hello(client, env!("CARGO_PKG_VERSION"), None);
        if self.host.is_some() {
            hello.capabilities = Some(vec![ClientCapability::WebHost]);
        }
        let welcome = self.hello(hello)?;
        handshake::expect_welcome(&welcome, false)?;
        self.accept(&welcome, client);
        self.snapshot()
    }

    /// As [`Session::handshake`] for a paired device: it proves itself with its key, and the engine
    /// has to prove itself with the key the pairing link named (ADR 0132).
    pub fn handshake_device(&self, client: &str, credential: &Credential) -> Result<Snapshot> {
        let (hello, expected) =
            credential.hello(client, env!("CARGO_PKG_VERSION"), &self.challenge)?;
        let welcome = self.hello(hello)?;
        expected.check(&welcome)?;
        handshake::expect_device_welcome(&welcome)?;
        self.accept(&welcome, client);
        self.snapshot()
    }

    /// The welcome passed every check: the engine may now push events.
    fn accept(&self, welcome: &Welcome, client: &str) {
        self.rpc.identify(welcome.role.clone(), client);
        self.on_a_mac.store(
            welcome
                .machine
                .as_ref()
                .is_some_and(|machine| machine.system == MachineSystem::Macos),
            Ordering::Relaxed,
        );
        *self.machine.lock().unwrap_or_else(PoisonError::into_inner) = welcome.machine.clone();
        let queued = {
            let mut early = self
                .early_commands
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.accepted.store(true, Ordering::Release);
            early.take().unwrap_or_default()
        };
        for (id, message) in queued {
            dispatch_web_command(&self.host, &self.rpc, method::WEB_COMMAND, &id, &message);
        }
    }

    fn hello(&self, hello: HelloParams) -> Result<Welcome> {
        Ok(serde_json::from_value(
            self.rpc.call(&Request::Hello(hello))?,
        )?)
    }

    fn snapshot(&self) -> Result<Snapshot> {
        let result: StateSnapshotResult = serde_json::from_value(
            self.rpc
                .call(&Request::StateSnapshot(StateSnapshotParams {}))?,
        )?;
        let assembly =
            std::mem::take(&mut *self.assembly.lock().unwrap_or_else(PoisonError::into_inner));
        let snapshot = Snapshot::from_pages(assembly.finish(result)?)?;
        self.cursor.store(snapshot.cursor, Ordering::Relaxed);
        Ok(snapshot)
    }

    pub fn subscribe_events(&self, since: u64) -> Result<()> {
        let request = Request::EventsSubscribe(EventsSubscribeParams {
            since: since.to_string(),
        });
        self.rpc.call(&request).map(|_| ())
    }

    /// Blocks until the connection ends and says why.
    pub fn wait(self) -> Error {
        self.reader.join().unwrap_or(Error::Disconnected)
    }
}

fn read_greeting(reader: &mut impl Read) -> Result<AuthChallengeEvent> {
    let Some(Frame::Json(bytes)) = Frame::read_from(reader)? else {
        return Err(Error::Invalid("the engine did not greet"));
    };
    Ok(handshake::expect_challenge(&serde_json::from_slice(
        &bytes,
    )?)?)
}

struct Router {
    /// See [`Session::accepted`].
    accepted: Arc<AtomicBool>,
    early_commands: EarlyCommands,
    rpc: Arc<Rpc>,
    assembly: Arc<Mutex<SnapshotAssembler>>,
    cursor: Arc<AtomicU64>,
    events: EventSink,
    streams: TerminalStreams,
    /// The attachments that come before the answers that name them (`Kind::Download`).
    attachments: ResponseAttachments,
    host: Option<Arc<Host>>,
    /// The carrier's view of the `move.updated` events of this connection.
    moves: Arc<Inbox>,
}

impl Router {
    fn run(mut self, mut input: impl Read) -> Error {
        let error = loop {
            match Frame::read_from(&mut input) {
                Ok(Some(frame)) => {
                    if let Err(error) = self.route(frame) {
                        break error;
                    }
                }
                Ok(None) => break Error::Disconnected,
                Err(error) => break error.into(),
            }
        };
        self.rpc.fail_all();
        self.rpc.close();
        error
    }

    fn route(&mut self, frame: Frame) -> Result<()> {
        match frame {
            Frame::Json(bytes) => self.message(serde_json::from_slice(&bytes)?),
            // Output of a terminal belongs to a subscription, which only an accepted engine has.
            Frame::Terminal { .. } if !self.accepted.load(Ordering::Acquire) => Ok(()),
            Frame::Terminal {
                pane_ref,
                generation,
                offset,
                bytes,
            } => {
                let output = self.streams.accept(pane_ref, generation, offset, bytes)?;
                self.emit_terminal(output)
            }
            // The frames of an answer come before it; one from an engine that is not accepted yet
            // is not an answer to anything of ours.
            Frame::Attachment { .. } if !self.accepted.load(Ordering::Acquire) => Ok(()),
            Frame::Attachment { header, bytes } => {
                self.attachments.accept(header, &bytes, Instant::now());
                Ok(())
            }
        }
    }

    fn message(&mut self, message: Value) -> Result<()> {
        if let Some(name) = message.get("method").and_then(Value::as_str) {
            // Before the welcome is accepted the other end is not known to be the engine: its
            // notifications are ignored, and any `web.command` is kept until `accept` runs.
            if !self.accepted.load(Ordering::Acquire) {
                let Some(id) = message.get("id") else {
                    return Ok(());
                };
                if name != method::WEB_COMMAND || self.host.is_none() {
                    return Ok(());
                }
                let mut early = self
                    .early_commands
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(queued) = &mut *early {
                    if queued.len() < EARLY_COMMANDS {
                        queued.push((id.clone(), message.clone()));
                    }
                    return Ok(());
                }
            }
            match message.get("id") {
                None => {
                    self.notification(name, message.get("params").cloned().unwrap_or(Value::Null))?
                }
                // The only request an engine makes of a client is a web host call.
                Some(id) => dispatch_web_command(&self.host, &self.rpc, name, id, &message),
            }
            return Ok(());
        }
        match message.get("id").and_then(Value::as_u64) {
            Some(id) => self.response(id, &message),
            // An error without an id means the engine is closing the connection.
            None => match message.get("error") {
                Some(error) => Err(Error::Remote(serde_json::from_value::<RpcError>(
                    error.clone(),
                )?)),
                None => Ok(()),
            },
        }
    }

    fn response(&mut self, id: u64, message: &Value) -> Result<()> {
        // The caller may have timed out already.
        let Some(pending) = self.rpc.take(id) else {
            return Ok(());
        };
        if let Some(error) = message.get("error") {
            let error = serde_json::from_value::<RpcError>(error.clone())?;
            pending.complete(Err(Error::Remote(error)));
            return Ok(());
        }
        let result = message.get("result").cloned().unwrap_or(Value::Null);
        if pending.kind == Kind::Download {
            let answer = self.download(result);
            pending.complete_with(answer);
            return Ok(());
        }
        if pending.kind == Kind::StreamSubscribe {
            // Frames follow the answer immediately, so the stream is tracked before they do.
            let info = serde_json::from_value::<StreamInfo>(result.clone())?;
            self.streams.install(&info)?;
        }
        pending.complete(Ok(result));
        Ok(())
    }

    /// The answer of a download: its result, and the bytes of the attachment it names in `data`. A
    /// bad answer fails the call, never the connection.
    fn download(&mut self, result: Value) -> Result<Answer> {
        let reference = result
            .get("data")
            .cloned()
            .ok_or(Error::Invalid("the answer names no attachment"))
            .and_then(|data| Ok(serde_json::from_value::<AttachmentRef>(data)?))?;
        let id = attachment_header(&reference.attachment_id)?;
        let declared = reference
            .bytes
            .parse::<usize>()
            .map_err(|_| Error::Invalid("the attachment's size is not a number"))?;
        let bytes = self
            .attachments
            .take(id, declared, Instant::now())
            .map_err(|missing| Error::Invalid(missing.kind()))?;
        Ok(Answer {
            result,
            attachment: Some(bytes),
        })
    }

    fn notification(&mut self, method: &str, params: Value) -> Result<()> {
        let Ok(name) = serde_json::from_value::<EventName>(Value::String(method.to_owned())) else {
            return Ok(());
        };
        if let Some(text) = params.get("eventId").and_then(Value::as_str) {
            let next: u64 = text
                .parse()
                .map_err(|_| Error::Invalid("event id is not a decimal"))?;
            if next <= self.cursor.load(Ordering::Relaxed) {
                return Ok(());
            }
            self.cursor.store(next, Ordering::Relaxed);
        }
        self.moves.accept(name, &params);
        match name {
            EventName::StateSnapshotPart => {
                let part = serde_json::from_value(params)?;
                self.assembly
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(part)?;
                self.rpc.snapshot_part_arrived();
                Ok(())
            }
            EventName::StreamReplayStart => {
                let output = self.streams.start(&serde_json::from_value(params)?)?;
                self.emit_terminal(output)
            }
            EventName::StreamGap => {
                let output = self.streams.gap(&serde_json::from_value(params)?)?;
                self.emit_terminal(output)
            }
            EventName::StreamReplayDone => {
                let output = self.streams.finish(&serde_json::from_value(params)?)?;
                self.emit_terminal(output)
            }
            EventName::StreamResized => self.streams.resized(&serde_json::from_value(params)?),
            EventName::PaneClosed => {
                // The pane's stream positions end with it, so they cannot pile up.
                let event: PaneClosedEvent = serde_json::from_value(params.clone())?;
                self.streams.remove(&event.pane_id);
                self.emit(Event::Notification { name, params })
            }
            _ => self.emit(Event::Notification { name, params }),
        }
    }

    fn emit_terminal(
        &self,
        output: impl IntoIterator<Item = crate::streams::StreamOutput>,
    ) -> Result<()> {
        output
            .into_iter()
            .try_for_each(|output| self.emit(Event::Terminal(output)))
    }

    /// Blocks while the application has `EVENT_QUEUE` events waiting: a reader that waits stops
    /// taking bytes off the socket, so a flood of output slows the engine down instead of
    /// filling memory. A closed queue means the application is quitting.
    fn emit(&self, event: Event) -> Result<()> {
        self.events
            .send_blocking(event)
            .map_err(|_| Error::Disconnected)
    }
}

/// Runs the engine's `web.command` on a thread of its own: the page may take a while, and
/// the reader must go on taking what the engine sends. A connection that claimed no host
/// role is never asked, and one that is, by an engine that is not the local one, is refused
/// and nothing is drawn: a remote engine is shown, never obeyed (contract 22, section 7).
fn dispatch_web_command(
    host: &Option<Arc<Host>>,
    rpc: &Arc<Rpc>,
    name: &str,
    id: &Value,
    message: &Value,
) {
    if name != method::WEB_COMMAND {
        return;
    }
    let Some(host) = host else {
        let refusal = Host::refusal("This connection does not host web panes.");
        if let Err(error) = rpc.respond(id, refusal) {
            soyeht_platform::log::failure("desktop.web_command_refusal_failed", &error);
        }
        return;
    };
    let (host, rpc, id) = (Arc::clone(host), Arc::clone(rpc), id.clone());
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let mut command = String::new();
        let outcome = match serde_json::from_value::<WebCommandParams>(params) {
            Ok(params) => {
                command = serde_json::to_string(&params.command).unwrap_or_default();
                host.execute(&params)
            }
            Err(error) => {
                soyeht_platform::log::failure(
                    "desktop.web_command_unreadable",
                    &Error::from(error),
                );
                Host::refusal("The web command is invalid.")
            }
        };
        // What the host did and how long it took: a command slower than the engine's own wait
        // is otherwise a silence on both sides.
        let result = match &outcome.result {
            Ok(_) => "ok".to_owned(),
            Err(refusal) => format!("{:?}", refusal.data.kind),
        };
        soyeht_platform::log::event(
            "desktop.web_command",
            &[
                ("command", command.trim_matches('"')),
                ("result", &result),
                ("ms", &started.elapsed().as_millis().to_string()),
            ],
        );
        if let Err(error) = rpc.respond(&id, outcome) {
            soyeht_platform::log::failure("desktop.web_host_response_failed", &error);
        }
    });
}

#[cfg(test)]
mod tests;
