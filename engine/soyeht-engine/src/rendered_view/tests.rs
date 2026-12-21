//! The rendered view of a terminal pane: bound by the session id Soyeht chose, never guessed, read
//! off the lock and followed only while a client reads it.

use super::*;
use crate::{
    hooks::Hooks, outbox, supervisor_link::tests::Manual, terminal_harness::TerminalHarnessSession,
    test_panes::insert_terminal_pane,
};
use serde_json::json;
use soyeht_protocol::frame::Frame;
use std::{
    io::Write,
    sync::{Arc, atomic::AtomicI64},
};

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

/// The folder the records are looked for in, in place of the person's home.
struct Home(PathBuf);

impl Hooks for Home {
    fn record_home(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

struct Rig {
    core: Core,
    connection: String,
    receiver: outbox::Receiver,
    clock: Arc<Manual>,
    home: PathBuf,
    pane: String,
    /// The epoch of the last page a read got: the cursor a client holds is the two.
    epoch: Option<String>,
    _folder: crate::test_paths::Folder,
}

fn user_line(id: &str) -> String {
    format!(
        "{{\"type\":\"user\",\"uuid\":\"{id}\",\"message\":{{\"role\":\"user\",\"content\":\"{id}\"}}}}\n"
    )
}

impl Rig {
    /// A terminal pane that runs a harness Soyeht started with `SESSION` (or one it did not
    /// start: `bound` false).
    fn new(bound: bool) -> Self {
        let directory = std::env::temp_dir().join(format!("soyeht-view-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(directory.join("home")).unwrap();
        let home = directory.join("home");
        let mut core = Core::open_with(&directory, Arc::new(Home(home.clone()))).unwrap();
        core.background = crate::offload::Background::inline();
        let clock = Arc::new(Manual(AtomicI64::new(1_000_000)));
        core.clock = clock.clone();
        let pane = insert_terminal_pane(&mut core, &directory, "claude", false);
        if bound {
            let (key, generation) = {
                let stored = &core.panes[&pane].stored;
                (stored.instance_key.clone(), stored.pane.generation)
            };
            core.terminal_harnesses.insert(
                pane.clone(),
                TerminalHarnessSession::for_test(&key, generation, SESSION),
            );
        }
        let (sender, receiver) = outbox::channel();
        let connection = core.connect(true, true, sender).unwrap();
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"view-test","clientVersion":"1","protocolVersion":1}});
        core.dispatch(&connection, hello).unwrap();
        core.clients.get_mut(&connection).unwrap().events = true;
        Self {
            core,
            connection,
            receiver,
            clock,
            home,
            pane,
            epoch: None,
            _folder: crate::test_paths::Folder::new(directory),
        }
    }

    /// A bound pane whose record holds one message, read once by a client and with the events of
    /// that read taken: the state most of the follow cases start from.
    fn read_once() -> Self {
        let mut rig = Self::new(true);
        rig.append(&user_line("a"));
        rig.advance(interval());
        rig.read(None).unwrap();
        rig.changes();
        rig
    }

    /// How many items a whole read holds, the pane being live.
    fn live_items(&mut self) -> usize {
        let page = self.read(None).unwrap();
        assert_eq!(page["state"], "live");
        page["items"].as_array().map_or(0, Vec::len)
    }

    fn record(&self) -> PathBuf {
        self.home
            .join(format!(".claude/projects/-work/{SESSION}.jsonl"))
    }

    fn append(&self, text: &str) {
        let path = self.record();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn advance(&self, milliseconds: i64) {
        self.clock
            .0
            .fetch_add(milliseconds, std::sync::atomic::Ordering::SeqCst);
    }

    fn read(&mut self, after: Option<&str>) -> Result<Value> {
        let epoch = self.epoch.clone();
        self.read_with(after, epoch.as_deref())
    }

    /// A read whose cursor is `after` of the view `epoch` named.
    fn read_with(&mut self, after: Option<&str>, epoch: Option<&str>) -> Result<Value> {
        let mut params = json!({"paneId": self.pane});
        if let Some(after) = after {
            params["afterSeq"] = json!(after);
        }
        if let Some(epoch) = epoch {
            params["epoch"] = json!(epoch);
        }
        let page = self.call("pane.view.read", params)?;
        self.epoch = page["epoch"].as_str().map(str::to_owned);
        Ok(page)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let request = json!({"jsonrpc":"2.0","id":2,"method":method,"params":params});
        match self.core.dispatch_inline(&self.connection, request)? {
            Outcome::Reply(value) => Ok(value),
            _ => panic!("{method} did not reply with a value"),
        }
    }

    /// The names of the notifications the connection was sent since the last call.
    fn notifications(&mut self) -> Vec<(String, Value)> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let mut found = Vec::new();
        loop {
            let next = runtime.block_on(async {
                tokio::time::timeout(Duration::from_millis(20), self.receiver.next()).await
            });
            let Ok(Ok(Some(packet))) = next else {
                return found;
            };
            if let Frame::Json(bytes) = packet.frame {
                let message: Value = serde_json::from_slice(&bytes).unwrap();
                found.push((
                    message["method"].as_str().unwrap_or("").to_owned(),
                    message["params"].clone(),
                ));
            }
        }
    }

    fn changes(&mut self) -> Vec<Value> {
        self.notifications()
            .into_iter()
            .filter(|(name, _)| name == "pane.view.changed")
            .map(|(_, params)| params)
            .collect()
    }
}

fn interval() -> i64 {
    RENDERED_VIEW_POLL_MS as i64
}

#[test]
fn a_pane_whose_harness_soyeht_did_not_start_is_unbound_and_nothing_is_looked_for() {
    let mut rig = Rig::new(false);
    // A record that would be the newest in the folder is not taken for this pane's.
    rig.append(&user_line("x"));
    let page = rig.read(None).unwrap();
    assert_eq!(page["state"], "unbound");
    assert_eq!(page["items"], json!([]));
    assert!(page.get("harness").is_none());
}

#[test]
fn a_bound_pane_waits_for_its_record_and_then_shows_it() {
    let mut rig = Rig::new(true);
    let page = rig.read(None).unwrap();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["harness"], "registry.claude-acp");
    assert_eq!(rig.changes().len(), 0);

    rig.append(&(user_line("a") + &user_line("b")));
    rig.advance(interval());
    let page = rig.read(None).unwrap();
    assert_eq!(rig.live_items(), 2);
    assert_eq!(page["lastSeq"], "2");
    assert_eq!(page["ignoredRecords"], 0);
    // The clients were told the state and the newest `seq` changed.
    assert_eq!(
        rig.changes(),
        vec![json!({"paneId": rig.pane, "state": "live", "lastSeq": "2"})]
    );
}

#[test]
fn a_read_before_the_interval_does_not_read_the_record_again() {
    let mut rig = Rig::read_once();
    rig.append(&user_line("b"));
    // Not due yet: the page is what the engine holds.
    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["items"], json!([]));
    rig.advance(interval());
    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(page["items"][0]["localId"], "b");
}

#[test]
fn the_tick_follows_a_record_a_client_reads_and_tells_the_clients() {
    let mut rig = Rig::read_once();

    rig.append(&user_line("b"));
    rig.advance(interval());
    advance(&mut rig.core).unwrap();
    let told = rig.changes();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["lastSeq"], "2");
    // Nothing new: nothing is said.
    rig.advance(interval());
    advance(&mut rig.core).unwrap();
    assert!(rig.changes().is_empty());
}

#[test]
fn a_record_nobody_reads_any_more_is_not_followed() {
    let mut rig = Rig::read_once();
    rig.append(&user_line("b"));
    rig.advance(RENDERED_VIEW_WATCH_SEC as i64 * 1000 + 1);
    advance(&mut rig.core).unwrap();
    assert!(rig.changes().is_empty());
    let mut next = crate::tick_due::Next::default();
    let now = rig.core.now_ms();
    dues(&rig.core, &mut next, now);
    assert!(next.soonest().is_none());
    // A read takes it up again, and the view it let go is taken whole.
    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["reset"], true);
    assert_eq!(page["items"][1]["localId"], "b");
}

#[test]
fn a_record_that_goes_away_is_pending_again_and_found_by_its_name_when_it_comes_back() {
    let mut rig = Rig::new(true);
    rig.append(&user_line("a"));
    rig.advance(interval());
    assert_eq!(rig.read(None).unwrap()["state"], "live");
    std::fs::remove_file(rig.record()).unwrap();
    rig.advance(interval());
    assert_eq!(rig.read(None).unwrap()["state"], "pending");
    rig.append(&user_line("c"));
    rig.advance(interval());
    // What is under the name now is another record: the clients take the page whole.
    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["reset"], true);
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(page["items"][0]["localId"], "c");
}

#[test]
fn a_view_is_for_a_terminal_pane_that_is_open_and_a_number_is_a_number() {
    let mut rig = Rig::new(true);
    assert!(
        rig.call("pane.view.read", json!({"paneId": "nope"}))
            .is_err()
    );
    assert!(rig.read(Some("x")).is_err());
    rig.core.panes.get_mut(&rig.pane).unwrap().stored.closed = true;
    assert!(rig.read(None).is_err());
    // A closed pane's entry is forgotten by the tick.
    advance(&mut rig.core).unwrap();
    assert!(rig.core.rendered_views().entries.is_empty());
}

#[test]
fn a_record_nobody_reads_is_let_go_and_the_next_read_takes_the_page_whole() {
    let mut rig = Rig::read_once();
    rig.advance(RENDERED_VIEW_WATCH_SEC as i64 * 1000 + 1);
    advance(&mut rig.core).unwrap();
    let held = rig.core.rendered_views().entries.get(&rig.pane);
    assert!(
        held.is_some_and(
            |entry| entry.tail.is_none() && entry.view.page(None, None).items.is_empty()
        )
    );

    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["reset"], true);
    assert_eq!(page["items"][0]["localId"], "a");
    // Read again at once, nothing is reset.
    let last = page["lastSeq"].as_str().unwrap().to_owned();
    assert_eq!(rig.read(Some(&last)).unwrap()["reset"], false);
}

#[test]
fn a_client_whose_view_the_engine_no_longer_holds_is_told_to_take_the_page_whole() {
    let mut rig = Rig::new(true);
    rig.append(&(user_line("a") + &user_line("b") + &user_line("c")));
    rig.advance(interval());
    // The engine began to hold this record when a client that read before asks after 57, a
    // cursor this view never gave: it takes the page whole, items and all.
    let page = rig.read(Some("57")).unwrap();
    assert_eq!(page["reset"], true);
    let ids: Vec<_> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["localId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(page["lastSeq"], "3");
    // A second device that holds an old cursor is told the same, whoever asked first.
    let second = rig.read(Some("41")).unwrap();
    assert_eq!(second["reset"], true);
    assert_eq!(second["items"].as_array().map(Vec::len), Some(3));
    // One that holds a cursor the view gave is not.
    let current = rig.read(Some("3")).unwrap();
    assert_eq!(current["reset"], false);
    assert_eq!(current["items"], json!([]));
}

#[test]
fn a_cursor_from_another_view_of_the_pane_takes_the_page_whole_whatever_its_number() {
    let mut rig = Rig::new(true);
    let lines: String = (0..100).map(|n| user_line(&format!("m{n}"))).collect();
    rig.append(&lines);
    rig.advance(interval());
    // What a phone holds from before the engine restarted: a number that this view also has.
    let page = rig
        .read_with(Some("57"), Some("from-the-old-engine"))
        .unwrap();
    assert_eq!(page["reset"], true);
    assert_eq!(page["items"].as_array().map(Vec::len), Some(100));
    assert_eq!(page["items"][0]["localId"], "m0");
    // No epoch at all is no cursor of this view either.
    assert_eq!(rig.read_with(Some("57"), None).unwrap()["reset"], true);

    // A cursor of this view (the page's own epoch) pages on, whatever the number.
    let epoch = page["epoch"].as_str().unwrap().to_owned();
    let after = rig.read_with(Some("57"), Some(&epoch)).unwrap();
    assert_eq!(after["reset"], false);
    assert_eq!(after["items"].as_array().map(Vec::len), Some(43));
    assert_eq!(after["items"][0]["localId"], "m57");
    assert_eq!(after["epoch"], epoch);

    // The engine starts the view anew (the pane's session changes): the epoch is another.
    rig.core.rendered_views_mut().entries.clear();
    let again = rig.read_with(Some("100"), Some(&epoch)).unwrap();
    assert_eq!(again["reset"], true);
    assert_ne!(again["epoch"], epoch);
}
