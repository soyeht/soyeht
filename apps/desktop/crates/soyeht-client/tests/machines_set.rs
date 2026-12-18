//! Two engines in one session (contract 22, slice F3): the local one and a machine reached by
//! `ssh`, each with its own connection, reconnect and ids, and the rules about which engine
//! answered.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{
    Command, Event,
    autostart::Autostart,
    machines::{Held, MachineId, Route, Set, Target},
    web_host::{Host, Page, Pages},
};
use soyeht_platform::local::Listener;
use soyeht_protocol::{frame::read_json, method};
use std::{path::PathBuf, sync::Arc, time::Duration};

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
use fake_engine::{FakeEngine, wait_for};
use fake_ssh::{Fake, Pipes, bridges};

struct NoPane;

impl Pages for NoPane {
    fn page(&self, _: &str) -> Option<Arc<dyn Page>> {
        None
    }
}

/// A session of the local engine, which a scripted engine answers at `listener`, and the machines
/// `hosts` that an `ssh` of the test reaches; each machine has its own scripted engine.
struct Session {
    set: Set,
    listener: Listener,
    ssh: Fake,
    pipes: Vec<Pipes>,
    directory: PathBuf,
}

fn session(name: &str, hosts: &[&str]) -> Session {
    let directory = std::env::temp_dir().join(format!("soyeht-set-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let socket = directory.join("e.sock");
    let listener = Listener::bind(&socket).unwrap();
    let (ssh, pipes) = bridges(name, hosts);
    let host = Some(Arc::new(Host::new(Arc::new(NoPane))));
    let set = Set::open_with(socket, Autostart::Off, host, ssh.program.clone());
    Session {
        set,
        listener,
        ssh,
        pipes,
        directory,
    }
}

impl Session {
    fn add(&mut self, host: &str) -> MachineId {
        let target = Target::parse(&format!("ana@{host}")).unwrap();
        self.set.add(host, Route::Ssh { target })
    }

    fn events(&self, id: &MachineId) -> async_channel::Receiver<Event> {
        self.set.machine(id).unwrap().events.clone()
    }

    fn finish(self) {
        drop(self.set);
        std::fs::remove_dir_all(&self.ssh.directory).unwrap();
        std::fs::remove_dir_all(&self.directory).unwrap();
    }
}

/// The local engine, answering with the id `shared`, once the client has reported it connected.
fn local_answers_as_shared(session: &Session) -> FakeEngine {
    let mut local = FakeEngine::accept_as(&session.listener, "shared");
    local.handshake();
    wait_for(&session.events(&MachineId::local()), |e| {
        matches!(e, Event::Connected(_))
    });
    local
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

#[test]
fn a_second_route_to_one_engine_is_refused_whichever_connects_first() {
    let mut session = session("same", &["a-box", "b-box"]);
    let (first, second) = (session.add("a-box"), session.add("b-box"));
    let (first_events, second_events) = (session.events(&first), session.events(&second));
    let mut one = FakeEngine::greeting(session.pipes[0].open(), "shared");
    one.handshake();
    wait_for(&first_events, |e| matches!(e, Event::Connected(_)));
    // The later of two `ssh` routes is closed before it is told anything. The pipe the program's
    // helper holds open ends with the engine of the test.
    let mut two = FakeEngine::greeting(session.pipes[1].open(), "shared");
    assert!(
        read_json::<serde_json::Value>(&mut two.0)
            .unwrap()
            .is_none()
    );
    drop(two);
    wait_for(&second_events, |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });

    // The local engine answering with the same id displaces the one that was connected.
    let _local = local_answers_as_shared(&session);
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

    assert_eq!(session.set.confirm(&id, "new").as_deref(), Some("old"));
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
