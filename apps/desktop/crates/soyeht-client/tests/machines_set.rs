//! Two engines in one session (contract 22, slice F3): the local one and a machine reached by
//! `ssh`, each with its own connection, reconnect and ids, and the rules about which engine
//! answered.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{
    Command, Event,
    machines::{Held, MachineId},
    r#move::Computers,
};
use soyeht_protocol::{frame::read_json, method};
use std::time::Duration;

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
#[path = "support/session.rs"]
mod session_support;
use fake_engine::{FakeEngine, wait_for};
use session_support::{Session, local_answers_as, session};

fn local_answers_as_shared(session: &Session) -> FakeEngine {
    local_answers_as(session, "shared")
}

fn type_into(session: &Session, id: &MachineId, text: &str) {
    let command = Command::Input {
        pane_id: "t1".into(),
        bytes: text.as_bytes().to_vec(),
    };
    session
        .set
        .machine(id)
        .unwrap()
        .engine
        .send(command)
        .unwrap();
}

#[test]
fn two_engines_are_two_connections_with_their_own_ids_and_reconnects_and_a_window_that_hosts_the_local_one()
 {
    let mut session = session("two", &["gpu-box"]);
    let remote_id = session.add("gpu-box");
    let (local_events, remote_events) = (
        session.events(&MachineId::local()),
        session.events(&remote_id),
    );
    let mut local = FakeEngine::accept_as(&session.listener, "local-1");
    let mut remote = FakeEngine::greeting(session.pipes[0].open(), "box-1");
    let (hello_local, hello_remote) = (local.handshake_hello(), remote.handshake_hello());
    // The window's browser is offered to the local engine only.
    assert_eq!(hello_local["params"]["capabilities"], json!(["web_host"]));
    assert!(hello_remote["params"]["capabilities"].is_null());
    wait_for(&local_events, |e| matches!(e, Event::Connected(_)));
    wait_for(&remote_events, |e| matches!(e, Event::Connected(_)));

    // Each engine is sent what is typed for it and nothing of the other's.
    type_into(&session, &remote_id, "remote");
    type_into(&session, &MachineId::local(), "local");
    let typed = remote.expect(method::PANE_INPUT);
    assert_eq!(typed["params"]["bytes"], "cmVtb3Rl");
    remote.reply(&typed, json!({"acceptedBytes": 6}));
    let typed = local.expect(method::PANE_INPUT);
    assert_eq!(typed["params"]["bytes"], "bG9jYWw=");
    local.reply(&typed, json!({"acceptedBytes": 5}));

    // The local engine goes away and is dialled again; the other does not notice.
    drop(local);
    wait_for(&local_events, |e| matches!(e, Event::Disconnected(_)));
    let mut again = FakeEngine::accept_as(&session.listener, "local-1");
    again.handshake();
    wait_for(&local_events, |e| matches!(e, Event::Connected(_)));
    assert!(
        remote_events.try_recv().is_err(),
        "the other engine was disturbed"
    );
    type_into(&session, &remote_id, "!");
    let typed = remote.expect(method::PANE_INPUT);
    assert_eq!(typed["params"]["bytes"], "IQ==");
    remote.reply(&typed, json!({"acceptedBytes": 1}));
    drop(remote);
    session.finish();
}

/// The client closes the route of `pipe` without a word when `engine_id` answers on it.
fn closed_on_greeting(pipe: &fake_ssh::Pipes, engine_id: &str) {
    let mut route = FakeEngine::greeting(pipe.open(), engine_id);
    assert!(
        read_json::<serde_json::Value>(&mut route.0)
            .unwrap()
            .is_none()
    );
}

/// Two `ssh` machines that `engine_id` answers for: the first is connected, and the later one was
/// closed before it was told anything. The pipe the program's helper holds open ends with the
/// engine of the test.
fn two_routes_to_one_engine(
    name: &str,
    engine_id: &str,
) -> (
    Session,
    [MachineId; 2],
    [async_channel::Receiver<Event>; 2],
    FakeEngine<fake_ssh::Duplex>,
) {
    let mut session = session(name, &["a-box", "b-box"]);
    let ids = ["a-box", "b-box"].map(|host| session.add(host));
    let events = ids.each_ref().map(|id| session.events(id));
    let mut one = FakeEngine::greeting(session.pipes[0].open(), engine_id);
    one.handshake();
    wait_for(&events[0], |e| matches!(e, Event::Connected(_)));
    closed_on_greeting(&session.pipes[1], engine_id);
    wait_for(&events[1], |e| matches!(e, Event::Held(Held::SameEngine)));
    (session, ids, events, one)
}

#[test]
fn a_second_route_to_one_engine_is_refused_whichever_connects_first() {
    let (session, _, [first_events, _second_events], mut one) =
        two_routes_to_one_engine("same", "shared");

    // The local engine answering with the same id displaces the one that was connected.
    let _local = local_answers_as_shared(&session);
    let computers = session.set.computers(&MachineId::local());
    assert!(
        computers.source.is_some() && computers.others.is_empty(),
        "a session does not move to the engine it is on"
    );
    assert!(
        read_json::<serde_json::Value>(&mut one.0)
            .unwrap()
            .is_none()
    );
    drop(one);
    wait_for(&first_events, |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
    session.finish();
}

#[test]
fn a_hold_that_comes_while_the_handshake_is_under_way_ends_the_route_before_its_snapshot() {
    let mut session = session("midway", &["a-box"]);
    let ssh_id = session.add("a-box");
    let ssh_events = session.events(&ssh_id);
    // The ssh machine greets as `shared`, is admitted, and its `hello` is not answered yet.
    let mut one = FakeEngine::greeting(session.pipes[0].open(), "shared");
    let hello = one.expect(method::HELLO);
    // The local engine answers with the same id and displaces it.
    let _local = local_answers_as_shared(&session);
    // The answer to `hello` comes late: the route is already closed and asks for nothing more.
    one.reply(
        &hello,
        json!({"engineVersion": "0", "protocolVersion": 1, "connectionId": "c1",
        "role": "human_local", "capabilities": [], "dbId": "db"}),
    );
    assert!(
        read_json::<serde_json::Value>(&mut one.0)
            .unwrap()
            .is_none()
    );
    drop(one);
    wait_for(&ssh_events, |e| matches!(e, Event::Held(Held::SameEngine)));
    session.finish();
}

#[test]
fn a_machine_that_answers_as_another_engine_reuses_nothing_until_the_person_confirms() {
    let mut session = session("changed", &["gpu-box"]);
    let id = session.add("gpu-box");
    let events = session.events(&id);
    let mut first = FakeEngine::greeting(session.pipes[0].open(), "old");
    first.handshake();
    wait_for(&events, |e| matches!(e, Event::Connected(_)));
    // The machine is set up again: its route is lost, and what answers next is another engine.
    drop(first);
    wait_for(&events, |e| matches!(e, Event::Disconnected(_)));
    let mut second = FakeEngine::greeting(session.pipes[0].open(), "new");
    // It is closed with nothing said to it.
    assert!(
        read_json::<serde_json::Value>(&mut second.0)
            .unwrap()
            .is_none()
    );
    drop(second);
    let Event::Held(held) = wait_for(&events, |e| matches!(e, Event::Held(_))) else {
        unreachable!()
    };
    assert_eq!(
        held,
        Held::Changed {
            recorded: "old".into(),
            answered: "new".into()
        }
    );
    wait_for(&events, |e| matches!(e, Event::Disconnected(_)));
    // A held machine is not dialled again by the timer.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(events.try_recv().is_err());

    assert_eq!(
        session.set.confirm(&id, "new").unwrap().as_deref(),
        Some("old")
    );
    let mut third = FakeEngine::greeting(session.pipes[0].open(), "new");
    // A new connection starts from a handshake and a snapshot of its own.
    third.handshake();
    wait_for(&events, |e| matches!(e, Event::Connected(_)));
    assert_eq!(session.set.saved()[0].engine_id.as_deref(), Some("new"));
    drop(third);
    session.finish();
}

#[test]
fn a_wake_reaches_every_engine_and_a_removed_machine_is_gone() {
    let mut session = session("wake", &["gpu-box"]);
    let id = session.add("gpu-box");
    let mut remote = FakeEngine::greeting(session.pipes[0].open(), "box-1");
    remote.handshake();
    wait_for(&session.events(&id), |e| matches!(e, Event::Connected(_)));
    session.set.wake();
    remote.expect(method::ENGINE_STATUS);
    session.set.remove(&id);
    assert!(session.set.machine(&id).is_none() && session.set.saved().is_empty());
    drop(remote);
    session.finish();
}

/// Each computer a move is given: its name, its engine and whether it offers `session-move`.
fn told(computers: &Computers) -> Vec<(String, String, Option<bool>)> {
    let all = computers.source.iter().chain(&computers.others);
    all.map(|computer| {
        let offered = computer.machine.capabilities();
        let moves = offered.map(|offered| offered.contains(&json!("session-move")));
        let peer = computer.peer.clone();
        (peer.name, peer.engine_id, moves)
    })
    .collect()
}

#[test]
fn a_move_starts_from_the_machine_in_view_and_is_given_the_others_the_window_has_met() {
    let mut session = session("moves", &["gpu-box", "nas"]);
    let (local, id) = (MachineId::local(), session.add("gpu-box"));
    session.add("nas");
    // `nas` says nothing, but its pipes are opened: an `ssh` that waits for them outlives the test.
    let _silent = session.pipes[1].open();
    let events = session.events(&id);
    assert!(told(&session.set.computers(&local)).is_empty());
    let moves = [("capabilities", json!(["session-move"]))];
    let mut here = FakeEngine::accept_as(&session.listener, "local-1");
    here.handshake_on(Some("linux"), &[], &moves);
    wait_for(&session.events(&local), |e| {
        matches!(e, Event::Connected(_))
    });
    let mut there = FakeEngine::greeting(session.pipes[0].open(), "box-1");
    there.handshake_offering(&[], &moves);
    wait_for(&events, |e| matches!(e, Event::Connected(_)));
    // This computer goes by the name its engine gives, another by the name it is saved with, and
    // `nas`, which never answered, has no engine to name.
    let mine = ("box".to_owned(), "local-1".to_owned(), Some(true));
    let other = ("gpu-box".to_owned(), "box-1".to_owned(), Some(true));
    let given = told(&session.set.computers(&local));
    assert_eq!(given, [mine.clone(), other.clone()]);
    let given = told(&session.set.computers(&id));
    assert_eq!(given, [other.clone(), mine.clone()]);

    // A machine that dropped is still there for the move that is open on it.
    drop(there);
    wait_for(&events, |e| matches!(e, Event::Disconnected(_)));
    let given = told(&session.set.computers(&local));
    assert_eq!(given, [mine.clone(), other]);

    // What the old engine offered is not the word of the one the person accepts in its place.
    session.set.confirm(&id, "box-2").unwrap();
    let given = told(&session.set.computers(&local));
    assert_eq!(given, [mine, ("gpu-box".into(), "box-2".into(), None)]);
    session.finish();
}

#[test]
fn confirming_an_engine_another_member_holds_writes_nothing_and_holds_it_as_same_engine() {
    let mut session = session("confirm-same", &["a-box", "b-box"]);
    let (first, second) = (session.add("a-box"), session.add("b-box"));
    let (first_events, second_events) = (session.events(&first), session.events(&second));
    let mut one = FakeEngine::greeting(session.pipes[0].open(), "e1");
    one.handshake();
    wait_for(&first_events, |e| matches!(e, Event::Connected(_)));
    drop(one);
    wait_for(&first_events, |e| matches!(e, Event::Disconnected(_)));
    // First answers as "e2" and is held as Changed.
    let mut changed = FakeEngine::greeting(session.pipes[0].open(), "e2");
    assert!(
        read_json::<serde_json::Value>(&mut changed.0)
            .unwrap()
            .is_none()
    );
    drop(changed);
    wait_for(&first_events, |e| {
        matches!(e, Event::Held(Held::Changed { .. }))
    });
    // Before the person confirms, second claims "e2".
    let mut two = FakeEngine::greeting(session.pipes[1].open(), "e2");
    two.handshake();
    wait_for(&second_events, |e| matches!(e, Event::Connected(_)));
    // Confirming first for "e2" is refused, writes nothing, and holds first as SameEngine.
    assert_eq!(
        session.set.confirm(&first, "e2"),
        Err(soyeht_protocol::client_policy::MACHINE_SAME_ENGINE)
    );
    assert_eq!(session.set.saved()[0].engine_id.as_deref(), Some("e1"));
    session.set.machine(&first).unwrap().engine.try_again();
    let mut again = FakeEngine::greeting(session.pipes[0].open(), "e2");
    assert!(
        read_json::<serde_json::Value>(&mut again.0)
            .unwrap()
            .is_none()
    );
    drop(again);
    wait_for(&first_events, |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
    drop(two);
    session.finish();
}

#[test]
fn confirming_a_changed_engine_retries_a_machine_held_as_the_same_engine() {
    let (session, [first, _], [first_events, second_events], one) =
        two_routes_to_one_engine("confirm-frees", "e1");
    wait_for(&second_events, |e| matches!(e, Event::Disconnected(_)));
    drop(one);
    wait_for(&first_events, |e| matches!(e, Event::Disconnected(_)));
    closed_on_greeting(&session.pipes[0], "e2");
    wait_for(&first_events, |e| {
        matches!(e, Event::Held(Held::Changed { .. }))
    });
    wait_for(&first_events, |e| matches!(e, Event::Disconnected(_)));
    session.set.confirm(&first, "e2").unwrap();
    let mut one_new = FakeEngine::greeting(session.pipes[0].open(), "e2");
    one_new.handshake();
    wait_for(&first_events, |e| matches!(e, Event::Connected(_)));
    let mut two = FakeEngine::greeting(session.pipes[1].open(), "e1");
    two.handshake();
    wait_for(&second_events, |e| matches!(e, Event::Connected(_)));
    drop((one_new, two));
    session.finish();
}
