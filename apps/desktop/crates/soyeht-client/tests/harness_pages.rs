//! The harness list, which the engine hands over in pages, against a scripted engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_client::{Command, Engine, Event};
use soyeht_protocol::{ErrorKind, client_policy, error_code, method};

#[path = "support/fake_engine.rs"]
mod fake_engine;
use fake_engine::{FakeEngine, accept_connected, listen, next};

/// The next request for a page of the list, which must start at `cursor` and ask for a rescan as
/// `rescan` says.
fn page_request(remote: &mut FakeEngine, cursor: Option<&str>, rescan: bool) -> Value {
    let request = remote.expect(method::HARNESS_LIST);
    let params = &request["params"];
    assert_eq!(params.get("cursor").and_then(Value::as_str), cursor);
    assert_eq!(params["limit"], client_policy::PAGE_SIZE_HARNESSES);
    assert_eq!(params.get("rescan"), rescan.then_some(&Value::Bool(true)));
    request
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

fn listed(event: Event) -> Vec<String> {
    let Event::Harnesses(harnesses) = event else {
        panic!("expected the harness list, got {event:?}");
    };
    harnesses.into_iter().map(|harness| harness.id).collect()
}

#[test]
fn the_harness_list_is_read_to_its_last_page_and_rescanned_once() {
    let (listener, path) = listen("harnesses");
    let (engine, inbox) = Engine::start(path.clone());
    let mut remote = accept_connected(&listener, &inbox);
    engine
        .send(Command::LoadHarnesses { rescan: true })
        .unwrap();
    let first = page_request(&mut remote, None, true);
    remote.reply(&first, page("h1", Some("c2")));
    let second = page_request(&mut remote, Some("c2"), false);
    remote.reply(&second, page("h2", Some("c3")));
    let third = page_request(&mut remote, Some("c3"), false);
    remote.reply(&third, page("h3", None));
    assert_eq!(listed(next(&inbox)), ["h1", "h2", "h3"]);
    engine.stop();
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_harness_list_whose_later_page_fails_is_not_shown() {
    let (listener, path) = listen("harness-fail");
    let (engine, inbox) = Engine::start(path.clone());
    let mut remote = accept_connected(&listener, &inbox);
    let load = Command::LoadHarnesses { rescan: false };
    engine.send(load.clone()).unwrap();
    let first = page_request(&mut remote, None, false);
    remote.reply(&first, page("h1", Some("c2")));
    let second = page_request(&mut remote, Some("c2"), false);
    remote.refuse(
        &second,
        "resync_required",
        error_code(&ErrorKind::ResyncRequired),
        "Catalogue changed; reload the first page",
    );
    // The person is told, and the page that did arrive is not passed on as the list.
    let told = next(&inbox);
    assert!(matches!(told, Event::Problem { .. }), "got {told:?}");
    // The next read starts again from the first page.
    engine.send(load).unwrap();
    let again = page_request(&mut remote, None, false);
    remote.reply(&again, page("h9", None));
    assert_eq!(listed(next(&inbox)), ["h9"]);
    engine.stop();
    let _ = std::fs::remove_file(path);
}
