//! The harness list, which the engine hands over in pages, against a scripted engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_client::{Command, Engine, Event};
use soyeht_protocol::{ErrorKind, HarnessEnvironmentIssue, client_policy, error_code, method};
use std::path::PathBuf;

#[path = "support/fake_engine.rs"]
mod fake_engine;
use fake_engine::{FakeEngine, accept_connected, listen, wait_for};

/// A client connected to a scripted engine.
struct Rig {
    engine: Engine,
    inbox: async_channel::Receiver<Event>,
    remote: FakeEngine,
    path: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let (listener, path) = listen(name);
        let (engine, inbox) = Engine::start(path.clone());
        let remote = accept_connected(&listener, &inbox);
        Self {
            engine,
            inbox,
            remote,
            path,
        }
    }

    fn load(&self, rescan: bool) {
        self.engine.send(Command::LoadHarnesses { rescan }).unwrap();
    }

    /// The next request for a page of the list, which must start at `cursor` and ask for a rescan
    /// as `rescan` says.
    fn page_request(&mut self, cursor: Option<&str>, rescan: bool) -> Value {
        let request = self.remote.expect(method::HARNESS_LIST);
        let params = &request["params"];
        assert_eq!(params.get("cursor").and_then(Value::as_str), cursor);
        assert_eq!(params["limit"], client_policy::PAGE_SIZE_HARNESSES);
        assert_eq!(params.get("rescan"), rescan.then_some(&Value::Bool(true)));
        request
    }

    /// Answers the next request, which asks for the page at `cursor`, with `answer`.
    fn answer(&mut self, cursor: Option<&str>, rescan: bool, answer: Value) {
        let request = self.page_request(cursor, rescan);
        self.remote.reply(&request, answer);
    }

    /// Refuses the next request, which asks for the page at `cursor`: the list changed.
    fn refuse_as_changed(&mut self, cursor: Option<&str>) {
        let request = self.page_request(cursor, false);
        self.remote.refuse(
            &request,
            "resync_required",
            error_code(&ErrorKind::ResyncRequired),
            "Catalogue changed; reload the first page",
        );
    }

    /// What the application is told next about the list, within the deadline of `wait_for`.
    fn told(&self) -> Event {
        wait_for(&self.inbox, |event| {
            matches!(event, Event::Harnesses(..) | Event::HarnessesFailed)
        })
    }

    fn failed(&self) {
        let told = self.told();
        assert!(matches!(told, Event::HarnessesFailed), "got {told:?}");
    }

    fn listed(&self) -> (Vec<String>, Option<HarnessEnvironmentIssue>) {
        let Event::Harnesses(harnesses, issue) = self.told() else {
            panic!("expected the harness list");
        };
        let ids = harnesses.into_iter().map(|harness| harness.id).collect();
        (ids, issue)
    }

    fn end(self) {
        self.engine.stop();
        let _ = std::fs::remove_file(self.path);
    }
}

/// A page that lists the harness `id` and names the page after it, if there is one.
fn page(id: &str, next_cursor: Option<&str>) -> Value {
    let mut page = json!({"items": [{"id": id, "name": id, "available": true,
        "capabilities": [], "options": [], "authMethods": []}]});
    if let Some(cursor) = next_cursor {
        page["nextCursor"] = json!(cursor);
    }
    page
}

#[test]
fn the_harness_list_is_read_to_its_last_page_and_rescanned_once() {
    let mut rig = Rig::new("harnesses");
    rig.load(true);
    rig.answer(None, true, page("h1", Some("c2")));
    rig.answer(Some("c2"), false, page("h2", Some("c3")));
    rig.answer(Some("c3"), false, page("h3", None));
    assert_eq!(
        rig.listed(),
        (["h1", "h2", "h3"].map(String::from).into(), None)
    );
    rig.end();
}

#[test]
fn the_trouble_with_the_environment_that_a_page_tells_arrives_with_the_list() {
    let mut rig = Rig::new("harness-env");
    rig.load(false);
    rig.answer(None, false, page("h1", Some("c2")));
    let mut second = page("h2", None);
    second["environmentIssue"] = json!(HarnessEnvironmentIssue::ProbeTimedOut);
    rig.answer(Some("c2"), false, second);
    assert_eq!(rig.listed().1, Some(HarnessEnvironmentIssue::ProbeTimedOut));
    rig.end();
}

#[test]
fn a_harness_list_whose_later_page_fails_is_not_shown() {
    let mut rig = Rig::new("harness-fail");
    rig.load(false);
    rig.answer(None, false, page("h1", Some("c2")));
    let second = rig.page_request(Some("c2"), false);
    rig.remote.refuse(
        &second,
        "internal_error",
        error_code(&ErrorKind::InternalError),
        "The catalogue could not be read",
    );
    // The page that did arrive is not passed on as the list.
    rig.failed();
    // The next read starts again from the first page.
    rig.load(false);
    rig.answer(None, false, page("h9", None));
    assert_eq!(rig.listed().0, ["h9"]);
    rig.end();
}

#[test]
fn a_list_that_changed_between_two_pages_is_read_once_more_from_the_first() {
    let mut rig = Rig::new("harness-again");
    rig.load(true);
    rig.answer(None, true, page("old", Some("c2")));
    rig.refuse_as_changed(Some("c2"));
    // From the first page, and with no second rescan.
    rig.answer(None, false, page("h1", Some("d2")));
    rig.answer(Some("d2"), false, page("h2", None));
    assert_eq!(rig.listed().0, ["h1", "h2"]);
    rig.end();
}

#[test]
fn a_list_that_keeps_changing_is_read_twice_and_no_more() {
    let mut rig = Rig::new("harness-churn");
    rig.load(false);
    for _ in 0..2 {
        rig.answer(None, false, page("h1", Some("c2")));
        rig.refuse_as_changed(Some("c2"));
    }
    rig.failed();
    // Nothing more was asked for: the next request is the next read's own, with its rescan.
    rig.load(true);
    rig.answer(None, true, page("h9", None));
    assert_eq!(rig.listed().0, ["h9"]);
    rig.end();
}

#[test]
fn an_engine_that_names_the_same_page_again_ends_the_read() {
    let mut rig = Rig::new("harness-loop");
    rig.load(false);
    rig.answer(None, false, page("h1", Some("c2")));
    rig.answer(Some("c2"), false, page("h2", Some("c2")));
    rig.failed();
    rig.end();
}
