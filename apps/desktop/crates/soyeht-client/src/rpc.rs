//! Request/response correlation over one connection. A caller blocks on `call`; the reader
//! thread completes the matching request when the response frame arrives.

use crate::attachments::Upload;
use crate::{Error, Result, transport::Closer, web_host::Outcome};
use serde_json::{Value, json};
use soyeht_protocol::{
    Actor, FileAuthor, Request, Role,
    attachment::attachment_frames,
    client_policy,
    frame::{Frame, write_json},
    limits, setting,
};
use std::{
    collections::HashMap,
    io::Write,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

/// How long a request may wait for its answer: the contract's, as on the Mac client.
const REQUEST_TIMEOUT: Duration = Duration::from_millis(client_policy::REQUEST_TIMEOUT_MS);

/// How long `request` may wait for its answer. Most answer within the contract's request time.
/// A switch of harness and a change of a configuration option wait on an agent that may start
/// cold (30 to 35 seconds on a slow machine), a folder listing may wait on a question on the
/// engine's screen and the keep-awake switch on the system taking or letting go of the wake lock;
/// the engine gives each its own deadline: the client waits that deadline and the margin, as the
/// Mac does (`engineDeadlineTimeout`). Giving up earlier shows a failure for a switch that then
/// completes, and ends the connection.
fn answer_deadline(request: &Request) -> Duration {
    let engine_seconds = match request {
        Request::PaneHarnessSwitch(_) => limits::HARNESS_SWITCH_TIMEOUT_SEC,
        Request::PaneConfigSet(_) => limits::NO_SIGNAL_SEC,
        Request::FolderList(_) => limits::FOLDER_LIST_TIMEOUT_SEC,
        // The source pushes to the person's origin with its own access, which can take longer
        // than a request; the engine answers when it has finished or at this deadline.
        Request::MovePush(_) => limits::MOVE_PUSH_TIMEOUT_SEC,
        Request::SettingsSet(params) if params.key == setting::POWER_KEEP_AWAKE => {
            limits::POWER_LOCK_WAIT_SEC
        }
        _ => return REQUEST_TIMEOUT,
    };
    Duration::from_secs(engine_seconds as u64)
        + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
}

/// What the reader must do besides delivering a successful result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// The result describes a stream the reader must start tracking before more frames arrive.
    StreamSubscribe,
    /// The result names, in `data`, an attachment whose frames came before it: the reader hands
    /// the caller its bytes with the result (`avatar.package.read`).
    Download,
}

/// What a caller gets back: the result, and the bytes of the attachment of a download.
pub struct Answer {
    pub result: Value,
    pub attachment: Option<Vec<u8>>,
}

pub struct Pending {
    pub kind: Kind,
    reply: mpsc::Sender<Result<Answer>>,
}

impl Pending {
    /// Hands the caller its result. False when the caller timed out and left, which is not an
    /// error: nobody is waiting any more.
    pub fn complete(self, result: Result<Value>) -> bool {
        self.complete_with(result.map(|result| Answer {
            result,
            attachment: None,
        }))
    }

    /// As [`Pending::complete`], for an answer that carries bytes.
    pub fn complete_with(self, answer: Result<Answer>) -> bool {
        self.reply.send(answer).is_ok()
    }
}

pub struct Rpc {
    writer: Mutex<Box<dyn Write + Send>>,
    /// None once the connection has ended (`fail_all`), so late callers fail at once.
    pending: Mutex<Option<HashMap<u64, Pending>>>,
    next_id: AtomicU64,
    close: Closer,
    /// The connection ended or stopped answering: nothing sent on it now arrives, though the
    /// application still holds it until the supervisor has taken it away.
    lost: AtomicBool,
    /// Who the engine took this connection for, known once the handshake is done.
    actor: OnceLock<Actor>,
}

impl Rpc {
    /// `first_id` continues numbering after the handshake requests.
    pub fn new(writer: Box<dyn Write + Send>, close: Closer, first_id: u64) -> Self {
        Self {
            writer: Mutex::new(writer),
            pending: Mutex::new(Some(HashMap::new())),
            next_id: AtomicU64::new(first_id),
            close,
            lost: AtomicBool::new(false),
            actor: OnceLock::new(),
        }
    }

    /// Records who the engine took this connection for, from its welcome.
    pub fn identify(&self, role: Role, client: &str) {
        self.actor.get_or_init(|| Actor {
            role,
            client: client.to_owned(),
            device_id: None,
            pane_id: None,
        });
    }

    /// The author of the files this connection writes: the engine refuses a write whose author is
    /// not the connection's own.
    pub fn author(&self) -> Result<FileAuthor> {
        let actor = self
            .actor
            .get()
            .ok_or(Error::Invalid("the connection is not authenticated"))?;
        Ok(FileAuthor {
            actor: actor.clone(),
            name: "you".to_owned(),
        })
    }

    /// Sends a typed request and waits for its result.
    pub fn call(&self, request: &Request) -> Result<Value> {
        self.call_with_uploads(request, &[])
    }

    /// As [`Rpc::call`], for a request that names attachments: their bytes go first, as binary
    /// frames, with nothing between them and the request.
    pub fn call_with_uploads(&self, request: &Request, uploads: &[Upload]) -> Result<Value> {
        self.exchange(request, uploads, Kind::Plain)
            .map(|answer| answer.result)
    }

    /// As [`Rpc::call`], for a request whose answer carries an attachment (`data`): the result
    /// and the bytes.
    pub fn call_download(&self, request: &Request) -> Result<(Value, Vec<u8>)> {
        let answer = self.exchange(request, &[], Kind::Download)?;
        let bytes = answer
            .attachment
            .ok_or(Error::Invalid("the answer has no attachment"))?;
        Ok((answer.result, bytes))
    }

    /// As [`Rpc::call`], waiting `deadline` for the answer instead of the usual time: the probe of a
    /// route after the system woke (contract 22, section 8).
    pub fn call_within(&self, request: &Request, deadline: Duration) -> Result<Value> {
        self.exchange_within(request, &[], Kind::Plain, deadline)
            .map(|answer| answer.result)
    }

    fn exchange(&self, request: &Request, uploads: &[Upload], plain: Kind) -> Result<Answer> {
        self.exchange_within(request, uploads, plain, answer_deadline(request))
    }

    fn exchange_within(
        &self,
        request: &Request,
        uploads: &[Upload],
        plain: Kind,
        deadline: Duration,
    ) -> Result<Answer> {
        let mut frames = Vec::new();
        for upload in uploads {
            frames.extend(attachment_frames(&upload.reference, &upload.bytes)?);
        }
        let kind = match request {
            Request::PaneStreamSubscribe(_) => Kind::StreamSubscribe,
            _ => plain,
        };
        let (method, message, id) = self.envelope(request)?;
        let (reply, answer) = mpsc::channel();
        {
            let mut pending = self.lock_pending();
            let Some(map) = pending.as_mut() else {
                return Err(Error::Disconnected);
            };
            map.insert(id, Pending { kind, reply });
        }
        if let Err(error) = self.write(&frames, &message) {
            if let Some(map) = self.lock_pending().as_mut() {
                map.remove(&id);
            }
            return Err(error);
        }
        match answer.recv_timeout(deadline) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(map) = self.lock_pending().as_mut() {
                    map.remove(&id);
                }
                // A connection that stops answering is replaced, as the Mac client does.
                self.close();
                Err(Error::Timeout(method))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::Disconnected),
        }
    }

    /// Answers a request of the engine (`web.command`): the picture it names goes first, as binary
    /// frames, with nothing between them and the answer; a refusal carries none.
    pub fn respond(&self, id: &Value, outcome: Outcome) -> Result<()> {
        let mut frames = Vec::new();
        let message = match outcome.result {
            Ok(result) => {
                if let Some((reference, bytes)) = &outcome.attachment {
                    frames.extend(attachment_frames(reference, bytes)?);
                }
                json!({"jsonrpc": "2.0", "id": id, "result": result})
            }
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        };
        self.write(&frames, &message)
    }

    /// Writes the frames and then the message, with nothing between them.
    fn write(&self, frames: &[Frame], message: &Value) -> Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        frames
            .iter()
            .try_for_each(|frame| frame.write_to(&mut *writer))
            .and_then(|()| write_json(&mut *writer, message))
            .and_then(|()| Ok(writer.flush()?))
            .map_err(|error| match error {
                soyeht_protocol::Error::Io(_) => {
                    self.lost.store(true, Ordering::SeqCst);
                    Error::Disconnected
                }
                refused => refused.into(),
            })
    }

    fn envelope(&self, request: &Request) -> Result<(String, Value, u64)> {
        let Value::Object(mut body) = serde_json::to_value(request)? else {
            return Err(Error::Invalid("request is not an object"));
        };
        let method = body
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        body.insert("jsonrpc".into(), json!("2.0"));
        body.insert("id".into(), json!(id));
        body.entry("params").or_insert_with(|| json!({}));
        Ok((method, Value::Object(body), id))
    }

    pub fn take(&self, id: u64) -> Option<Pending> {
        self.lock_pending().as_mut()?.remove(&id)
    }

    /// The connection is gone: every waiting caller learns it.
    pub fn fail_all(&self) {
        self.lost.store(true, Ordering::SeqCst);
        let waiting = self.lock_pending().take();
        for pending in waiting.into_iter().flatten().map(|(_, p)| p) {
            pending.complete(Err(Error::Disconnected));
        }
    }

    pub fn close(&self) {
        self.lost.store(true, Ordering::SeqCst);
        (self.close)();
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, Option<HashMap<u64, Pending>>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, params: Value) -> Request {
        serde_json::from_value(json!({"method": method, "params": params}))
            .expect("a request of the contract")
    }

    #[test]
    fn a_switch_of_harness_waits_for_the_engines_deadline_and_its_margin() {
        let switch = request(
            "pane.harness.switch",
            json!({"paneId": "p", "harness": "h", "idempotencyKey": "k"}),
        );
        assert_eq!(
            answer_deadline(&switch),
            Duration::from_secs(limits::HARNESS_SWITCH_TIMEOUT_SEC as u64)
                + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
        );
        assert!(answer_deadline(&switch) > REQUEST_TIMEOUT * 4);
    }

    /// A connection whose other end is gone.
    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_connection_that_takes_no_more_is_lost_before_it_is_taken_away() {
        let rpc = Rpc::new(Box::new(Broken), std::sync::Arc::new(|| {}), 1);
        assert!(!rpc.is_lost());
        let failed = rpc.call(&crate::commands::input_request("p", b"x"));
        assert!(matches!(failed, Err(Error::Disconnected)));
        assert!(rpc.is_lost());
        let ended = Rpc::new(Box::new(std::io::sink()), std::sync::Arc::new(|| {}), 1);
        ended.fail_all();
        assert!(ended.is_lost());
    }

    #[test]
    fn a_change_of_option_waits_for_the_engines_no_signal_deadline() {
        let set = request(
            "pane.config.set",
            json!({"paneId": "p", "configId": "c", "value": "v", "idempotencyKey": "k"}),
        );
        assert_eq!(
            answer_deadline(&set),
            Duration::from_secs(limits::NO_SIGNAL_SEC as u64)
                + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
        );
    }

    #[test]
    fn a_folder_listing_is_heard_to_say_that_it_is_late() {
        let list = request("folder.list", json!({}));
        assert_eq!(
            answer_deadline(&list),
            Duration::from_secs(limits::FOLDER_LIST_TIMEOUT_SEC as u64)
                + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
        );
    }

    #[test]
    fn a_push_of_the_branch_waits_for_the_engines_deadline_and_its_margin() {
        let push = request("move.push", json!({"paneId": "p", "idempotencyKey": "k"}));
        assert_eq!(
            answer_deadline(&push),
            Duration::from_secs(limits::MOVE_PUSH_TIMEOUT_SEC as u64)
                + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
        );
        assert!(answer_deadline(&push) > REQUEST_TIMEOUT * 4);
    }

    #[test]
    fn the_wake_lock_switch_waits_for_the_engines_system_wait_and_other_settings_do_not() {
        let key = |name: &str| {
            request(
                "settings.set",
                json!({"key": name, "value": true, "idempotencyKey": "k"}),
            )
        };
        assert_eq!(
            answer_deadline(&key(setting::POWER_KEEP_AWAKE)),
            Duration::from_secs(limits::POWER_LOCK_WAIT_SEC as u64)
                + Duration::from_millis(client_policy::ENGINE_DEADLINE_MARGIN_MS)
        );
        assert!(answer_deadline(&key(setting::POWER_KEEP_AWAKE)) > REQUEST_TIMEOUT * 2);
        assert_eq!(
            answer_deadline(&key(setting::POWER_BATTERY_FLOOR_PERCENT)),
            REQUEST_TIMEOUT
        );
    }

    #[test]
    fn every_other_request_keeps_the_contracts_request_time() {
        let focus = request("pane.focus", json!({"paneId": "p", "idempotencyKey": "k"}));
        assert_eq!(answer_deadline(&focus), REQUEST_TIMEOUT);
    }

    #[test]
    fn a_call_made_after_fail_all_fails_at_once_as_disconnected() {
        let rpc = Rpc::new(Box::new(std::io::sink()), std::sync::Arc::new(|| {}), 1);
        rpc.fail_all();
        let failed = rpc.call_within(
            &crate::commands::input_request("p", b"x"),
            Duration::from_millis(50),
        );
        assert!(matches!(failed, Err(Error::Disconnected)), "{failed:?}");
    }
}
