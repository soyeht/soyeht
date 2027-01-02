//! The turns of the commands that move or read the whole page of a pane.

use super::{
    tests::{FakePage, command, error_kind, host},
    *,
};
use serde_json::json;

const LONG: Duration = Duration::from_secs(60);

fn free() -> Result<(), HostError> {
    Ok(())
}

#[test]
fn commands_that_move_or_read_the_whole_page_take_turns_and_the_others_do_not() {
    let page = FakePage::changed(|_| {});
    let host = host(&page);
    let _reading = host
        .turns
        .acquire("pane-1", Instant::now() + LONG, free)
        .unwrap();
    let run = |kind, args| {
        let mut params = command(kind, "human", args);
        params.timeout_ms = 40;
        host.execute(&params)
    };
    for (kind, args) in [
        (WebCommandKind::Navigate, json!({"action": "reload"})),
        (WebCommandKind::Scroll, json!({"dy": 100})),
        (WebCommandKind::Read, json!({})),
        (WebCommandKind::Screenshot, json!({"fullPage": true})),
    ] {
        assert_eq!(error_kind(&run(kind, args)), ErrorKind::InternalError);
    }
    assert!(run(WebCommandKind::Snapshot, json!({})).result.is_ok());
    assert!(!takes_turn(&WebCommandKind::Screenshot, &json!({})));
    assert!(!takes_turn(&WebCommandKind::Wait, &json!({})));
}

#[test]
fn a_waiter_gets_the_turn_after_those_before_it_ended_or_left() {
    let turns = Turns::default();
    let until = Instant::now() + LONG;
    let first = turns.acquire("a", until, free).unwrap();
    assert!(turns.acquire("b", until, free).is_ok(), "another pane");
    assert!(turns.acquire("a", Instant::now(), free).is_err());
    let taken = turns.acquire("a", until, || Err(Handoff::took_over()));
    assert!(taken.is_err(), "the person has the page");
    let waiting = || turns.state.lock().unwrap().lines["a"].len();
    std::thread::scope(|scope| {
        let next = scope.spawn(|| turns.acquire("a", until, free).is_ok());
        while waiting() < 2 {
            std::thread::yield_now();
        }
        assert!(!next.is_finished());
        drop(first);
        assert!(next.join().unwrap());
    });
    assert!(turns.state.lock().unwrap().lines.is_empty());
}
