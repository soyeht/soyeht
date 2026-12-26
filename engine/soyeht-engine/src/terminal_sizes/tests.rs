//! What a replay says of the sizes its output was written at.

use super::*;
use crate::{
    core::Core,
    outbox,
    screen::Screen,
    test_panes::{self, Answering, human_client, insert_terminal_pane, notifications, pty_spawn},
    test_paths::Folder,
};
use serde_json::{Value, json};
use soyeht_protocol::method;
use soyeht_ptyd::wire::{Instance, Response};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

struct Rig {
    core: Core,
    pane: String,
    reader: String,
    told: outbox::Receiver,
    /// The position the supervisor says a size took effect at; one that does not say it when none.
    position: Arc<Mutex<Option<u64>>>,
    folder: Folder,
}

impl Rig {
    fn new() -> Self {
        let (mut core, directory) = test_panes::core_with_workspace("workspace");
        let position = Arc::new(Mutex::new(None));
        let said = Arc::clone(&position);
        core.link_supervisor(Box::new(Answering(move |request| {
            Ok(match (request, *said.lock().unwrap()) {
                (Request::Resize { read_through, .. }, Some(end_seq)) => {
                    assert!(read_through.is_some());
                    Response::Resized { end_seq }
                }
                _ => Response::Ok,
            })
        })));
        let pane = insert_terminal_pane(&mut core, &directory, "shell", false);
        let (reader, told) = human_client(&mut core);
        Self {
            core,
            pane,
            reader,
            told,
            position,
            folder: Folder::new(directory),
        }
    }

    fn write(&mut self, output: &str) {
        let screen = &mut self.core.panes.get_mut(&self.pane).unwrap().screen;
        let bytes = output.as_bytes().to_vec();
        screen
            .append_data_flushed(screen.next_offset(), bytes)
            .unwrap();
    }

    /// Gives the pane a size, which takes effect at `position` of what its process has written.
    fn resize(&mut self, cols: u32, position: Option<u64>) {
        *self.position.lock().unwrap() = position;
        let pane = &mut self.core.panes.get_mut(&self.pane).unwrap().stored.pane;
        pane.cols = cols;
        let saved = self.core.panes[&self.pane].stored.clone();
        self.core.apply_terminal_size(&self.pane, &saved).unwrap();
        self.core.apply_background();
    }

    fn told(&mut self, name: &str) -> Vec<Value> {
        notifications(&mut self.told)
            .into_iter()
            .filter(|(told, _)| told == name)
            .map(|(_, params)| params)
            .collect()
    }

    /// What `stream.replay_start` says to a client that opens the pane: `(offset, cols)` of each size.
    fn replayed(&mut self, from: Value) -> Option<Vec<(String, u64)>> {
        let params = json!({"paneId": self.pane, "from": from});
        self.core
            .stream_request(
                &self.reader,
                json!(1),
                method::PANE_STREAM_SUBSCRIBE,
                &params,
            )
            .unwrap();
        let start = self.told(event::STREAM_REPLAY_START).remove(0);
        let size = |size: &Value| {
            let offset = size["fromOffset"].as_str().unwrap().to_owned();
            (offset, size["cols"].as_u64().unwrap())
        };
        Some(start.get("sizes")?.as_array()?.iter().map(size).collect())
    }
}

fn sizes<const N: usize>(sizes: [(&str, u64); N]) -> Option<Vec<(String, u64)>> {
    Some(sizes.map(|(from, cols)| (from.to_owned(), cols)).to_vec())
}

#[test]
fn a_replay_says_the_size_each_stretch_was_written_at() {
    let mut rig = Rig::new();
    let instance = Instance {
        instance_id: "shell-instance".into(),
        supervisor_id: "answering".into(),
        spawn: pty_spawn("shell-key"),
        pid: 7,
        closed: false,
        exit_code: None,
    };
    // The process starts at 80 columns, and the pane is 120 wide from its tenth byte on.
    *rig.position.lock().unwrap() = Some(10);
    let saved = rig.core.panes[&rig.pane].stored.clone();
    rig.core
        .terminal_sizes()
        .note_start(&rig.pane, &saved, &instance.spawn);
    rig.core.send_size(&rig.pane, &saved);
    rig.core.apply_background();
    rig.write("0123456789prompt");
    // The engine has read 16 bytes when it asks, and four more were written before the size changed.
    rig.resize(56, Some(20));
    rig.write("lateredrawn");

    let tail = rig.replayed(json!("tail"));
    assert_eq!(tail, sizes([("0", 80), ("10", 120), ("20", 56)]));
    // A client that has the start of the output is told the size in force where it goes on.
    let from = json!({"streamId": "shell-stream", "offset": "16"});
    assert_eq!(rig.replayed(from), sizes([("16", 120), ("20", 56)]));
}

#[test]
fn a_client_that_follows_is_told_each_change_once() {
    let mut rig = Rig::new();
    rig.write("before the engine kept sizes");
    // Of a size nobody noted: the replay says nothing, and the client draws it as it always did.
    assert_eq!(rig.replayed(json!("tail")), None);
    rig.resize(56, Some(28));
    rig.resize(56, Some(28));
    let told = rig.told(event::STREAM_RESIZED);
    assert_eq!(
        told,
        [json!({"streamId": "shell-stream", "generation": 1,
            "size": {"fromOffset": "28", "cols": 56, "rows": 40}})]
    );
    assert_eq!(rig.replayed(json!("tail")), sizes([("28", 56)]));
}

/// The engine read what the program drew for its new size before the supervisor's answer came, and
/// the program writes nothing more before the engine ends.
#[test]
fn a_size_told_after_its_output_is_written_is_there_for_the_next_engine() {
    let mut rig = Rig::new();
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().screen.recording = true;
    rig.write("0123456789redrawn");
    rig.resize(56, Some(10));
    let limit = Instant::now() + Duration::from_secs(30);
    let written = |core: &mut Core| {
        let screen = &mut core.panes.get_mut(&pane).unwrap().screen;
        !screen.recorder().unwrap().has_waiting()
    };
    while !written(&mut rig.core) {
        assert!(Instant::now() < limit, "the size was never written");
        std::thread::sleep(Duration::from_millis(1));
        rig.core.apply_background();
    }
    let next = Screen::open(&rig.folder.join("sessions").join(&pane), true).unwrap();
    let (from, cols, rows) = (10, 56, 40);
    assert_eq!(next.sizes_since(0), [Size { from, cols, rows }]);
}

#[test]
fn a_supervisor_that_does_not_say_where_leaves_what_the_engine_had_read() {
    let mut rig = Rig::new();
    rig.write("prompt");
    rig.resize(56, None);
    rig.write("redrawn");
    assert_eq!(rig.replayed(json!("tail")), sizes([("6", 56)]));
}
