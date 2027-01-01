//! The JSON-RPC client of the engine rig.

use super::{NOTIFICATION_TIMEOUT, Rig, assertion_timeout};
use serde_json::{Value, json};
use soyeht_platform::local::{Stream, connect};
use soyeht_protocol::frame::Frame;
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub struct Client {
    pub socket: Stream,
    pub next: u64,
    pub messages: Vec<Frame>,
}

impl Client {
    /// Parameters of the notifications `method` received so far.
    pub fn notifications(&self, method: &str) -> Vec<Value> {
        self.messages
            .iter()
            .filter_map(|frame| {
                let Frame::Json(bytes) = frame else {
                    return None;
                };
                let value: Value = serde_json::from_slice(bytes).ok()?;
                (value["method"] == method).then(|| value["params"].clone())
            })
            .collect()
    }
    /// Waits for a notification `method` whose parameters satisfy `accept`.
    pub fn wait_for_notification(
        &mut self,
        method: &str,
        accept: impl Fn(&Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + NOTIFICATION_TIMEOUT;
        loop {
            self.call("engine.status", json!({}));
            if let Some(params) = self.notifications(method).into_iter().find(&accept) {
                return params;
            }
            assert!(Instant::now() < deadline, "{method} was not published");
            thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn wait_state(&mut self, pane: &str, state: &str) -> Value {
        let deadline = Instant::now() + assertion_timeout();
        loop {
            let view = self.pane(pane);
            if view["state"] == state && !(state == "idle" && has_pending_turn(&view)) {
                return view;
            }
            assert!(Instant::now() < deadline, "expected {state}: {view}");
            thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn section(&mut self, section: &str) -> Vec<Value> {
        self.snapshot()
            .1
            .into_iter()
            .filter(|p| p["section"] == section)
            .flat_map(|p| p["data"].as_array().unwrap().clone())
            .collect()
    }
    pub fn new(path: PathBuf) -> Self {
        Self::new_with_capabilities(path, json!([]))
    }
    pub fn new_with_capabilities(path: PathBuf, capabilities: Value) -> Self {
        Self::new_named(path, "runtime-test", capabilities)
    }
    pub fn new_named(path: PathBuf, name: &str, capabilities: Value) -> Self {
        let socket = connect(&path).unwrap();
        socket.set_read_timeout(Some(assertion_timeout())).unwrap();
        socket.set_write_timeout(Some(assertion_timeout())).unwrap();
        let mut client = Self {
            socket,
            next: 0,
            messages: vec![],
        };
        let Some(Frame::Json(bytes)) = Frame::read_from(&mut client.socket).unwrap() else {
            panic!("challenge")
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["method"],
            "auth.challenge"
        );
        let welcome = client.call(
            "hello",
            json!({"client":name,"clientVersion":"1","protocolVersion":1,
                "capabilities":capabilities}),
        );
        assert_eq!(welcome["role"], "human_local");
        client
    }
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.wait(id)
    }
    /// Sends a request without waiting for its reply; `wait` collects it.
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        Frame::Json(
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
                .unwrap(),
        )
        .write_to(&mut self.socket)
        .unwrap();
        id
    }
    /// Where the reply to request `id` is in `messages`, when it came before another one.
    fn early_reply(&self, id: u64) -> Option<usize> {
        self.messages.iter().position(|frame| {
            matches!(frame, Frame::Json(bytes)
                if serde_json::from_slice::<Value>(bytes).is_ok_and(|value| value["id"] == id))
        })
    }
    /// Whether the reply to request `id` came before a reply waited for since.
    pub fn has_reply(&self, id: u64) -> bool {
        self.early_reply(id).is_some()
    }
    /// Reads until the reply to request `id`, keeping every other frame in `messages`.
    pub fn wait(&mut self, id: u64) -> Value {
        let early = self.early_reply(id);
        if let Some(Frame::Json(bytes)) = early.map(|index| self.messages.remove(index)) {
            return serde_json::from_slice(&bytes).unwrap();
        }
        loop {
            let frame = Frame::read_from(&mut self.socket)
                .unwrap()
                .expect("server frame");
            if let Frame::Json(bytes) = &frame {
                let value: Value = serde_json::from_slice(bytes).unwrap();
                if value["id"] == id {
                    return value;
                }
            }
            self.messages.push(frame);
        }
    }
    pub fn call(&mut self, method: &str, params: Value) -> Value {
        let response = self.request(method, params);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }
    /// Adds the folder `path` as a workspace and returns its id.
    pub fn add_workspace(&mut self, path: &Path, key: &str) -> String {
        self.call(
            "workspace.create",
            json!({"name":key,"path":path,"idempotencyKey":key}),
        )["workspace"]["workspaceId"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    /// Opens `path` of a workspace in a preview tab.
    pub fn open_file(&mut self, workspace: &str, path: &str) -> Value {
        self.call(
            "file.open",
            json!({"workspaceId":workspace,"path":path,"preview":true,"idempotencyKey":format!("open-{path}")}),
        )
    }
    pub fn snapshot(&mut self) -> (Value, Vec<Value>) {
        self.messages.clear();
        let result = self.call("state.snapshot", json!({}));
        let parts = self
            .messages
            .iter()
            .filter_map(|f| {
                if let Frame::Json(b) = f {
                    let v: Value = serde_json::from_slice(b).unwrap();
                    (v["method"] == "state.snapshot_part").then_some(v["params"].clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(parts.len(), result["parts"].as_u64().unwrap() as usize);
        (result, parts)
    }
    /// Whether the pane's agent has a session, so its process is running.
    pub fn agent_started(&mut self, pane: &str) -> bool {
        self.pane(pane)["agent"]["sessionId"].is_string()
    }
    pub fn pane(&mut self, id: &str) -> Value {
        self.open_pane(id).expect("pane in snapshot")
    }
    /// The pane, or nothing once it is closed.
    pub fn open_pane(&mut self, id: &str) -> Option<Value> {
        self.snapshot()
            .1
            .into_iter()
            .filter(|p| p["section"] == "panes")
            .flat_map(|p| p["data"].as_array().unwrap().clone())
            .find(|p| p["paneId"] == id)
    }
    pub fn create(&mut self, rig: &Rig) -> (String, String) {
        self.create_in(&rig.path, "create-pane")
    }
    /// A workspace at `path` with a started terminal pane created under `key`; both ids.
    pub fn create_in(&mut self, path: &Path, key: &str) -> (String, String) {
        let workspace: String = self.call(
            "workspace.create",
            json!({"name":"Test","path":path,"idempotencyKey":Uuid::new_v4().to_string()}),
        )["workspace"]["workspaceId"]
            .as_str()
            .unwrap()
            .into();
        let pane: String = self.call(
            "pane.create",
            json!({"workspaceId":workspace,"mode":"terminal","idempotencyKey":key}),
        )["paneId"]
            .as_str()
            .unwrap()
            .into();
        let deadline = Instant::now() + assertion_timeout();
        while self.pane(&pane)["pid"].is_null() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        (workspace, pane)
    }
    pub fn tail(&mut self, pane: &str) -> (Value, Vec<Frame>) {
        self.messages.clear();
        let info = self.call(
            "pane.stream.subscribe",
            json!({"paneId":pane,"from":"tail"}),
        );
        let mut frames = std::mem::take(&mut self.messages);
        loop {
            let frame = Frame::read_from(&mut self.socket).unwrap().expect("replay");
            let done = if let Frame::Json(b) = &frame {
                serde_json::from_slice::<Value>(b).unwrap()["method"] == "stream.replay_done"
            } else {
                false
            };
            frames.push(frame);
            if done {
                break;
            }
        }
        frames.retain(|frame| match frame {
            Frame::Terminal { pane_ref, .. } => {
                Some(*pane_ref as u64) == info["binaryPaneRef"].as_u64()
            }
            _ => true,
        });
        (info, frames)
    }
}

/// An idle pane that is about to take a queued prompt, or still holds a turn,
/// is not at rest yet. A paused queue is at rest.
fn has_pending_turn(view: &Value) -> bool {
    let agent = &view["agent"];
    agent["activePromptId"].is_string()
        || (agent["queuePaused"] != true
            && agent["queue"]
                .as_array()
                .is_some_and(|queue| !queue.is_empty()))
}
