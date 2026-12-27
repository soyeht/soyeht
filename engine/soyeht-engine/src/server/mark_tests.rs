//! What a connection is sent does not leave before the commits it tells of are durable. A whole
//! connection is served over a socket, from the request to the answer, with an engine whose commits
//! are not durable before a flush. That is not the shipped engine yet: with `synchronous=FULL` nothing
//! waits, so a path that lost its mark on the way would show nowhere else.

use super::*;
use crate::{agents::sender_line::PeerProcess, commit_marks::Marks, test_paths};
use serde_json::json;
use soyeht_protocol::method;
use soyeht_protocol::{AvatarPackageReadResult, event};
use std::{
    sync::{Mutex, OnceLock, atomic::AtomicBool},
    time::Duration,
};

/// Only ends a test that would hang.
const HANGS: Duration = Duration::from_secs(60);

/// Makes a commit while a request does its disk work, off the lock: what the request answers is made
/// after that commit.
#[derive(Default)]
struct CommitsMeanwhile(OnceLock<Marks>);

impl Hooks for CommitsMeanwhile {
    fn before_disk_work(&self, _method: &str) {
        if let Some(marks) = self.0.get() {
            marks.commit_undurable();
        }
    }
}

/// An app on this computer, and the engine that serves it.
struct Served {
    core: Shared,
    marks: Marks,
    folder: test_paths::Folder,
    reader: transport::Reader,
    writer: transport::Writer,
    asked: u64,
}

impl Served {
    async fn new() -> Self {
        let folder = test_paths::scratch_folder("answer-marks");
        let hooks = Arc::new(CommitsMeanwhile::default());
        let core = Core::open_with(&folder, Arc::clone(&hooks) as Arc<dyn Hooks>).unwrap();
        let marks = core.marks().clone();
        let core = Arc::new(Mutex::new(core));
        let (engine, app) = soyeht_platform::local::asynchronous::pair().unwrap();
        let (from_app, to_app) = transport::local(engine);
        let (reader, writer) = transport::local(app);
        // Nothing asks for a catalogue here.
        let (catalog, _) = mpsc::channel(1);
        let shared = Arc::clone(&core);
        let origin = Origin::Local {
            signed_ui: false,
            process: PeerProcess::Unnamed,
        };
        tokio::spawn(connection(shared, catalog, origin, from_app, to_app));
        let mut served = Self {
            core,
            marks: marks.clone(),
            folder,
            reader,
            writer,
            asked: 0,
        };
        let hello = json!({"client":"mark-test","clientVersion":"1","protocolVersion":1});
        served.ask(method::HELLO, hello).await;
        served.frames_of_the_answer().await;
        hooks.0.set(marks).ok().unwrap();
        served.marks.lag();
        served
    }

    async fn ask(&mut self, method: &str, mut params: Value) {
        self.asked += 1;
        if method != method::HELLO {
            params["idempotencyKey"] = json!(uuid::Uuid::new_v4().to_string());
        }
        let request = json!({"jsonrpc":"2.0","id":self.asked,"method":method,"params":params});
        let frame = Frame::Json(serde_json::to_vec(&request).unwrap());
        self.writer.write(&frame).await.unwrap();
    }

    async fn frame(&mut self) -> Frame {
        tokio::time::timeout(HANGS, self.reader.next())
            .await
            .expect("no frame came")
            .unwrap()
            .expect("the connection ended")
    }

    /// Everything up to the answer to the last request, with that answer last.
    async fn frames_of_the_answer(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        loop {
            let frame = self.frame().await;
            let answers = value(&frame).is_some_and(|value| value["id"] == self.asked);
            frames.push(frame);
            if answers {
                return frames;
            }
        }
    }

    /// Nothing comes for the last request before the flush but what a terminal prints, and then all of
    /// it comes.
    async fn frames_after_the_flush(&mut self) -> Vec<Frame> {
        // Either it is held back, or it comes: no time is compared.
        let held_back = async {
            while !self.marks.hold_something_back() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::select! {
            biased;
            early = self.reader.next() => panic!("left before its commit was durable: {early:?}"),
            held = tokio::time::timeout(HANGS, held_back) => held.expect("nothing came or was held back"),
        }
        let printed = Frame::Terminal {
            pane_ref: 1,
            generation: 1,
            offset: 0,
            bytes: b"printed".to_vec(),
        };
        let current = Arc::new(AtomicBool::new(true));
        assert!(self.outbox().send_stream(printed.clone(), current));
        assert_eq!(self.frame().await, printed);
        self.marks.flush();
        self.frames_of_the_answer().await
    }

    /// Asks, and gives the answer, which is all that came and came after the flush.
    async fn answer(&mut self, method: &str, params: Value) -> Value {
        self.ask(method, params).await;
        let frames = self.frames_after_the_flush().await;
        assert_eq!(frames.len(), 1, "{frames:?}");
        value(&frames[0]).unwrap()
    }

    /// Makes a workspace of the folder `name`, and says which it is.
    fn workspace(&self, name: &str) -> Value {
        let path = self.folder.join(name);
        fs::create_dir(&path).unwrap();
        json!({"name":name,"path":path})
    }

    fn outbox(&self) -> Outbox {
        let core = self.core.lock().unwrap();
        core.clients.values().next().unwrap().outbox.clone()
    }
}

fn value(frame: &Frame) -> Option<Value> {
    let Frame::Json(bytes) = frame else {
        return None;
    };
    Some(serde_json::from_slice(bytes).unwrap())
}

#[tokio::test]
async fn an_answer_and_an_error_wait_for_the_commits_they_tell_of() {
    let mut served = Served::new().await;
    let params = served.workspace("one");
    let made = served.answer(method::WORKSPACE_CREATE, params).await;
    assert_eq!(made["result"]["workspace"]["name"], "one", "{made}");

    served.marks.commit_undurable();
    let unknown = json!({"paneId":uuid::Uuid::new_v4().to_string(),"name":"x"});
    let refused = served.answer(method::PANE_RENAME, unknown).await;
    assert!(refused["error"].is_object(), "{refused}");
}

/// What a hold tells the other clients is queued under the lock, before the answer.
#[tokio::test]
async fn an_event_waits_for_the_commits_it_tells_of() {
    let mut served = Served::new().await;
    served.marks.commit_undurable();
    // The events of the start come before the answer.
    served
        .ask(method::EVENTS_SUBSCRIBE, json!({"since":"0"}))
        .await;
    served.frames_after_the_flush().await;
    let params = served.workspace("one");
    served.ask(method::WORKSPACE_CREATE, params).await;
    let frames = served.frames_after_the_flush().await;
    let told = value(&frames[0]).unwrap();
    assert_eq!(told["method"], event::WORKSPACE_CREATED, "{told}");
}

#[tokio::test]
async fn an_answer_after_work_off_the_lock_waits_for_the_commits_made_until_then() {
    let mut served = Served::new().await;
    let params = served.workspace("one");
    let made = served.answer(method::WORKSPACE_CREATE, params).await;
    // The requests behind this one wait for it.
    let folder = json!({"workspaceId":made["result"]["workspace"]["workspaceId"],"path":""});
    let listed = served.answer(method::PROJECT_TREE_LIST, folder).await;
    assert!(listed["result"]["entries"].is_array(), "{listed}");
    // Those behind this one do not.
    let skill = json!({"name":"one-skill","description":"A skill."});
    let made = served.answer(method::SKILLS_CREATE, skill).await;
    assert!(made["result"].is_object(), "{made}");
    let removed = served
        .answer(method::SKILLS_DELETE, json!({"name":"one-skill"}))
        .await;
    assert_eq!(removed["result"]["removed"], true, "{removed}");
}

#[tokio::test]
async fn the_pages_of_a_snapshot_and_their_answer_wait_for_the_commits_they_tell_of() {
    let mut served = Served::new().await;
    served.marks.commit_undurable();
    served.ask(method::STATE_SNAPSHOT, json!({})).await;
    let frames = served.frames_after_the_flush().await;
    let answer = value(frames.last().unwrap()).unwrap();
    assert_eq!(answer["result"]["parts"], frames.len() - 1, "{answer}");
    assert!(frames.len() > 1);
}

/// What asks for an attachment needs a package or a move, so its outcome is given here to the function
/// that sends every other one of these.
#[tokio::test]
async fn an_attachment_and_its_answer_wait_for_the_commits_they_tell_of() {
    let mut served = Served::new().await;
    let id = uuid::Uuid::new_v4().to_string();
    let reference = AttachmentRef {
        attachment_id: id.clone(),
        mime_type: "image/png".into(),
        name: "face.png".into(),
        bytes: "4".into(),
    };
    let result = model::to_value(&AvatarPackageReadResult {
        avatar_id: id,
        package_hash: "0".repeat(64),
        path: "face.png".into(),
        offset: "0".into(),
        size: "4".into(),
        data: reference.clone(),
    })
    .unwrap();
    let outcome = Ok(Outcome::Attachment {
        result,
        reference,
        bytes: b"face".to_vec(),
    });
    served.asked += 1;
    let mark = served.marks.commit_undurable();
    let method = method::AVATAR_PACKAGE_READ;
    send_outcome(
        &served.outbox(),
        method,
        json!(served.asked),
        false,
        outcome,
        mark,
    )
    .await
    .unwrap();
    let frames = served.frames_after_the_flush().await;
    assert!(
        matches!(&frames[..], [Frame::Attachment { .. }, Frame::Json(_)]),
        "{frames:?}"
    );
}
