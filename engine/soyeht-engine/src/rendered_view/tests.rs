//! The rendered view of a terminal pane: bound by the session id Soyeht chose, never guessed, read
//! off the lock and followed only while a client reads it.

use super::*;
use crate::{
    hooks::Hooks, outbox, supervisor_link::tests::Manual, terminal_harness::TerminalHarnessSession,
    test_panes::insert_terminal_pane,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, AtomicUsize, Ordering},
    },
    time::Duration,
};

mod prompt;
mod say;
mod say_by_hand;
mod say_inbox;
mod say_mail;
mod say_restart;
mod say_screen;
mod say_stand_in;
#[cfg(unix)]
mod served;

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

/// What the looks at a pane's screen are told: how long one replays and how long it is said to
/// have taken (the engine's own when none), and how many there were.
#[derive(Default)]
struct Watched {
    limit: Mutex<Option<Duration>>,
    took: Mutex<Option<Duration>>,
    looks: AtomicUsize,
    entered: AtomicUsize,
}

/// The folder the records are looked for in, in place of the person's home.
struct Home(PathBuf, Arc<Watched>);

impl Hooks for Home {
    fn record_home(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn screen_look_limit(&self) -> Option<Duration> {
        self.1.entered.fetch_add(1, Ordering::SeqCst);
        *self.1.limit.lock().unwrap()
    }

    fn screen_look_took(&self, measured: Duration) -> Duration {
        self.1.looks.fetch_add(1, Ordering::Relaxed);
        self.1.took.lock().unwrap().unwrap_or(measured)
    }
}

/// Runs what `outcome` still waits for off the lock to its reply, `meanwhile` before each of it
/// is applied.
fn drive(
    rig: &mut Rig,
    mut outcome: Outcome,
    mut meanwhile: impl FnMut(&mut Rig),
) -> Result<Value> {
    loop {
        match outcome {
            Outcome::Reply(value) => return Ok(value),
            Outcome::Offload(offload) => {
                let (_, work, _) = offload.into_parts();
                let apply = work();
                meanwhile(rig);
                outcome = apply(&mut rig.core)?;
            }
            _ => panic!("the call gave neither a reply nor work"),
        }
    }
}

struct Rig {
    core: Core,
    connection: String,
    receiver: outbox::Receiver,
    clock: Arc<Manual>,
    home: PathBuf,
    pane: String,
    looks: Arc<Watched>,
    /// The stand-in terminal of `pane.view.say`, which draws what is pasted into it.
    terminal: Option<say_stand_in::Terminal>,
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
        let looks = Arc::new(Watched::default());
        let hooks = Arc::new(Home(home.clone(), looks.clone()));
        let mut core = Core::open_with(&directory, hooks).unwrap();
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
            looks,
            terminal: None,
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

    /// The clock goes back by an hour, and the tick is due at once.
    fn sets_the_clock_back(&self) {
        self.advance(-3_600_000);
        let mut next = crate::tick_due::Next::default();
        dues(&self.core, &mut next, self.core.now_ms());
        assert_eq!(next.soonest(), Some(Duration::ZERO));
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
        let connection = self.connection.clone();
        self.call_as(&connection, method, params)
    }

    fn call_as(&mut self, connection: &str, method: &str, params: Value) -> Result<Value> {
        let request = json!({"jsonrpc":"2.0","id":2,"method":method,"params":params});
        match self.core.dispatch_inline(connection, request)? {
            Outcome::Reply(value) => Ok(value),
            _ => panic!("{method} did not reply with a value"),
        }
    }

    /// A connection of the process the pane runs: it presents the pane's binding (ADR 0165), as a
    /// hook a harness in the pane runs does.
    fn pane_connection(&mut self) -> String {
        let binding = crate::pane_binding::binding_of(
            &self.core.engine_key,
            &self.core.panes[&self.pane].stored,
        );
        let (sender, _receiver) = outbox::channel();
        let connection = self.core.connect(true, true, sender).unwrap();
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"hook","clientVersion":"1","protocolVersion":1,"binding":binding}});
        self.core.dispatch(&connection, hello).unwrap();
        connection
    }

    fn bind(&mut self, connection: &str, harness: &str, session: &str) -> Result<Value> {
        self.call_as(
            connection,
            "pane.view.bind",
            json!({"harness": harness, "sessionId": session}),
        )
    }

    /// The notifications the connection was sent since the last call.
    fn notifications(&mut self) -> Vec<(String, Value)> {
        crate::test_panes::notifications(&mut self.receiver)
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
    assert!(held.is_some_and(
        |entry| entry.follower.is_none() && entry.view.page(None, None).items.is_empty()
    ));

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

const OTHER: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0002";

#[test]
fn a_harness_that_says_its_session_binds_a_pane_nothing_else_bound() {
    let mut rig = Rig::new(false);
    assert_eq!(rig.read(None).unwrap()["state"], "unbound");
    let hook = rig.pane_connection();
    let told = rig.bind(&hook, "registry.claude-acp", SESSION).unwrap();
    assert_eq!(told["paneId"], rig.pane);
    assert_eq!(told["harness"], "registry.claude-acp");
    // The clients that watch are told the pane has a record to look for.
    assert_eq!(
        rig.changes(),
        vec![json!({"paneId": rig.pane, "state": "pending", "lastSeq": "0"})]
    );
    assert_eq!(rig.read(None).unwrap()["state"], "pending");
    rig.append(&user_line("a"));
    rig.advance(interval());
    assert_eq!(rig.live_items(), 1);
    // The same thing said again changes nothing and tells nobody.
    rig.changes();
    rig.bind(&hook, "registry.claude-acp", SESSION).unwrap();
    assert!(rig.changes().is_empty());
}

#[test]
fn a_session_the_person_resumes_replaces_the_one_the_pane_was_started_with() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    rig.bind(&hook, "registry.claude-acp", OTHER).unwrap();
    // Nothing of the old record is in the view of the new session.
    let page = rig.read(None).unwrap();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["items"], json!([]));
    let other = rig
        .home
        .join(format!(".claude/projects/-work/{OTHER}.jsonl"));
    std::fs::write(other, user_line("z")).unwrap();
    rig.advance(interval());
    let page = rig.read(None).unwrap();
    assert_eq!(page["state"], "live");
    assert_eq!(page["items"][0]["localId"], "z");
}

#[test]
fn only_the_process_of_a_terminal_pane_may_tell_a_session_and_only_what_it_may_tell() {
    let mut rig = Rig::new(false);
    // The person's own connection is not a pane's.
    let own = rig.connection.clone();
    assert!(rig.bind(&own, "registry.claude-acp", SESSION).is_err());
    let hook = rig.pane_connection();
    assert!(rig.bind(&hook, "registry.unknown", SESSION).is_err());
    assert!(rig.bind(&hook, "registry.claude-acp", "../../etc").is_err());
    let relative = rig.call_as(
        &hook,
        "pane.view.bind",
        json!({"harness": "registry.claude-acp", "sessionId": SESSION, "transcriptPath": "a/b"}),
    );
    assert!(relative.is_err());
    assert_eq!(rig.read(None).unwrap()["state"], "unbound");
}

#[test]
fn the_path_a_harness_reports_must_be_the_record_its_session_names() {
    let mut rig = Rig::new(false);
    rig.append(&user_line("a"));
    let hook = rig.pane_connection();
    let right = soyeht_platform::fs::canonicalize(&rig.record()).unwrap();
    let told = |path: &std::path::Path| {
        json!({"harness": "registry.claude-acp", "sessionId": SESSION,
               "transcriptPath": path.to_string_lossy()})
    };
    rig.call_as(&hook, "pane.view.bind", told(&right)).unwrap();
    rig.advance(interval());
    assert_eq!(rig.live_items(), 1);

    // Another file is not the record: the view says it cannot read it, and shows nothing of it.
    let elsewhere = rig.home.join("elsewhere.jsonl");
    std::fs::write(&elsewhere, user_line("x")).unwrap();
    rig.call_as(&hook, "pane.view.bind", told(&elsewhere))
        .unwrap();
    rig.advance(interval());
    let page = rig.read(None).unwrap();
    assert_eq!(page["state"], "unreadable");
    assert_eq!(page["items"], json!([]));
}

#[test]
fn what_a_pane_was_told_ends_with_the_process_that_told_it() {
    let mut rig = Rig::new(false);
    let hook = rig.pane_connection();
    rig.bind(&hook, "registry.claude-acp", SESSION).unwrap();
    assert_eq!(rig.read(None).unwrap()["state"], "pending");
    // The pane's process is replaced (a restart, a recovery): the new one has said nothing.
    rig.core
        .panes
        .get_mut(&rig.pane)
        .unwrap()
        .stored
        .pane
        .generation += 1;
    advance(&mut rig.core).unwrap();
    assert_eq!(rig.read(None).unwrap()["state"], "unbound");
    assert!(rig.core.rendered_views().bound.is_empty());
}

#[test]
fn a_record_that_gives_nothing_is_looked_at_less_often_until_it_gives_something() {
    let mut rig = Rig::read_once();
    let step = |rig: &mut Rig| {
        let before = rig.core.now_ms();
        rig.advance(RENDERED_VIEW_IDLE_POLL_MS as i64);
        advance(&mut rig.core).unwrap();
        let entry = &rig.core.rendered_views().entries[&rig.pane];
        entry.next_step_ms - before - RENDERED_VIEW_IDLE_POLL_MS as i64
    };
    let gaps: Vec<i64> = (0..5).map(|_| step(&mut rig)).collect();
    // 500 ms at first, then each look that found nothing doubles it, up to the idle interval.
    assert_eq!(gaps, [500, 1000, 2000, 2000, 2000]);

    // The first new line takes it back to the poll interval.
    rig.append(&user_line("b"));
    advance_until_read(&mut rig);
    let entry = &rig.core.rendered_views().entries[&rig.pane];
    assert_eq!(entry.quiet, 0);
    // The next look is due in a poll interval, not in the idle one it was waiting for.
    assert_eq!(
        entry.next_step_ms,
        rig.core.now_ms() + RENDERED_VIEW_POLL_MS as i64
    );
    assert_eq!(poll_ms(0), RENDERED_VIEW_POLL_MS as i64);
}

fn advance_until_read(rig: &mut Rig) {
    rig.advance(RENDERED_VIEW_IDLE_POLL_MS as i64);
    advance(&mut rig.core).unwrap();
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

#[test]
fn only_a_terminal_panes_own_process_binds_never_an_agent_or_a_path_too_long() {
    let mut rig = Rig::new(false);
    // An agent pane's binding (the MCP one) speaks for messaging and tasks, not for a pane's view.
    let (sender, _receiver) = outbox::channel();
    let agent = rig.core.connect(true, true, sender).unwrap();
    rig.core.clients.get_mut(&agent).unwrap().actor = Some(soyeht_protocol::Actor {
        role: soyeht_protocol::Role::Agent,
        client: "mcp".into(),
        device_id: None,
        pane_id: None,
    });
    let refused = rig
        .bind(&agent, "registry.claude-acp", SESSION)
        .unwrap_err();
    assert_eq!(
        errors::kind(&refused),
        soyeht_protocol::ErrorKind::ForbiddenRole
    );
    assert!(rig.core.rendered_views().bound.is_empty());
    // The schema's bound on the reported path is enforced before the engine looks at it.
    let hook = rig.pane_connection();
    let long = format!("/{}", "a".repeat(1024));
    let error = rig
        .call_as(
            &hook,
            "pane.view.bind",
            json!({"harness": "registry.claude-acp", "sessionId": SESSION, "transcriptPath": long}),
        )
        .unwrap_err();
    assert_eq!(
        errors::kind(&error),
        soyeht_protocol::ErrorKind::InvalidParams
    );
}

#[test]
fn a_step_that_comes_back_to_an_entry_made_again_is_let_go() {
    let mut rig = Rig::read_once();
    rig.advance(interval());
    let work = begin_step(&mut rig.core, &rig.pane).unwrap();
    let epoch = work.epoch.clone();
    // The pane is bound to another record while the step runs: the entry is made again.
    let hook = rig.pane_connection();
    rig.bind(
        &hook,
        "registry.claude-acp",
        "0190aaaa-bbbb-cccc-dddd-eeeeffff0002",
    )
    .unwrap();
    rig.read(None).unwrap();
    let again = rig.core.rendered_views().entries[&rig.pane].epoch.clone();
    assert_ne!(again, epoch);
    finish_step(&mut rig.core, &rig.pane.clone(), &epoch, work.run()).unwrap();
    // Nothing of the old step's path or tail reached the new entry.
    let entry = &rig.core.rendered_views().entries[&rig.pane];
    assert!(entry.path.is_none() && entry.follower.is_none());
}

#[test]
fn what_is_kept_of_a_refused_hook_goes_with_its_pane() {
    let mut rig = Rig::new(false);
    let hook = rig.pane_connection();
    let error = rig
        .call_as(
            &hook,
            "pane.view.bind",
            json!({"harness": "registry.nothing", "sessionId": SESSION}),
        )
        .unwrap_err();
    assert_eq!(
        errors::kind(&error),
        soyeht_protocol::ErrorKind::InvalidParams
    );
    assert!(rig.core.rendered_views().refused.contains_key(&rig.pane));
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().stored.closed = true;
    rig.core.release_closed_pane(&pane).unwrap();
    assert!(!rig.core.rendered_views().refused.contains_key(&pane));
}

#[test]
fn a_read_whose_step_adopts_from_log_or_meets_a_bind_answers_pending_with_the_new_epoch() {
    let mut rig = Rig::read_once();
    let old_epoch = rig.epoch.clone().unwrap();
    let hook = rig.pane_connection();
    rig.advance(interval());
    let outcome = read(
        &mut rig.core,
        &json!({"paneId": rig.pane, "afterSeq": "1", "epoch": old_epoch}),
    )
    .unwrap();
    // A bind lands while the read is offloaded.
    let page = drive(&mut rig, outcome, |rig| {
        rig.bind(&hook, "registry.claude-acp", OTHER).unwrap();
    })
    .unwrap();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["harness"], "registry.claude-acp");
    assert_eq!(page["reset"], true);
    let mid_epoch = page["epoch"].as_str().unwrap().to_owned();
    assert_ne!(mid_epoch, old_epoch);

    // A pane that closes while its record is read has no view: the client keeps what it shows.
    rig.advance(interval());
    let outcome = read(&mut rig.core, &json!({"paneId": rig.pane})).unwrap();
    let closed = rig.pane.clone();
    let refused = drive(&mut rig, outcome, |rig| {
        rig.core.panes.get_mut(&closed).unwrap().stored.closed = true;
    });
    assert!(refused.is_err());
    rig.core.panes.get_mut(&closed).unwrap().stored.closed = false;

    // A step learns a new session from the log and adopts it via `bind::adopt`.
    let pane = rig.pane.clone();
    let adopted = "0190aaaa-bbbb-cccc-dddd-eeeeffff0003";
    finish_step(
        &mut rig.core,
        &pane,
        &mid_epoch,
        Ok(Done::logged(adopted.into())),
    )
    .unwrap();
    ensure_entry(&mut rig.core, &pane);
    let page = view_page(
        &rig.core,
        &pane,
        Ask {
            after: None,
            epoch: None,
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["harness"], "registry.claude-acp");
    assert_ne!(page["epoch"].as_str().unwrap(), mid_epoch);
}

#[test]
fn a_timed_out_or_unstartable_step_resets_the_view_on_the_next_read() {
    for times_out in [true, false] {
        let mut rig = Rig::read_once();
        rig.advance(interval());
        if times_out {
            let work = begin_step(&mut rig.core, &rig.pane).unwrap();
            let late = Err(errors::internal("timed out"));
            finish_step(&mut rig.core, &rig.pane, &work.epoch, late).unwrap();
        } else {
            rig.core.background = crate::offload::Background::unstartable();
            assert!(advance(&mut rig.core).is_err());
            rig.core.background = crate::offload::Background::inline();
        }
        std::fs::write(rig.record(), user_line("b")).unwrap();
        rig.advance(interval());
        let page = rig.read(Some("1")).unwrap();
        let first = &page["items"][0]["localId"];
        assert_eq!((&page["reset"], first), (&json!(true), &json!("b")));
        assert!(page["items"][1].is_null());
    }
}

#[test]
fn a_clock_step_back_makes_a_records_next_step_due_now() {
    let mut rig = Rig::read_once();
    rig.append(&user_line("b"));
    rig.sets_the_clock_back();
    let page = rig.read(Some("1")).unwrap();
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(page["items"][0]["localId"], "b");
}
