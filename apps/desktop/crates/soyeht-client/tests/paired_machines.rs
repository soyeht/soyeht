//! A machine reached as a paired device, in a session with the local engine and an `ssh` machine
//! (contract 22, sections 3 and 5): which route wins when two reach one engine, and what removing
//! the machine does at the other end.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_client::{
    Error, Event,
    device::Cancel,
    machines::{Cause, Held, MachineId, NotAdded, NotKept, Reason, Removal, Route},
};
use soyeht_protocol::{
    DeviceRevokeParams, ErrorKind, Request, client_policy, frame::read_json, limits, method,
    pairing_link,
};
use std::{
    net::TcpListener,
    time::{Duration, Instant},
};

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
#[path = "support/paired_engine.rs"]
mod paired_engine;
#[path = "support/session.rs"]
mod session_support;
#[path = "support/mod.rs"]
mod support;
use fake_engine::{FakeEngine, wait_for};
use paired_engine::{
    DEVICE_ID, Revoke, dead_credential, greeting_as, impostor, paired_engine,
    paired_engine_asking_for_a_code, paired_engine_refusing, paired_engine_that,
};
use session_support::{Session, local_answers_as, session};

fn connected(session: &Session, id: &MachineId) {
    wait_for(&session.events(id), |e| matches!(e, Event::Connected(_)));
}

/// The `route` of the `ssh` machine is closed by the client, which holds the machine.
fn is_held_as_the_same_engine(
    session: &Session,
    ssh: &MachineId,
    mut route: FakeEngine<fake_ssh::Duplex>,
) {
    assert!(
        read_json::<serde_json::Value>(&mut route.0)
            .unwrap()
            .is_none()
    );
    drop(route);
    wait_for(&session.events(ssh), |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
}

/// The `ssh` machine greets with `engine_id` and is closed before it is told anything.
fn ssh_is_closed_as_the_same_engine(session: &Session, ssh: &MachineId, engine_id: &str) {
    let route = FakeEngine::greeting(session.pipes[0].open(), engine_id);
    is_held_as_the_same_engine(session, ssh, route);
}

#[test]
fn a_paired_route_wins_over_an_ssh_route_to_the_same_engine_whichever_came_first() {
    // The ssh route is first and connected: the paired one displaces it.
    let mut first = session("paired-after", &["a-box"]);
    let ssh = first.add("a-box");
    let mut route = FakeEngine::greeting(first.pipes[0].open(), "mac");
    route.handshake();
    connected(&first, &ssh);
    let paired = first
        .set
        .add(
            "mac",
            Route::Paired {
                credential: paired_engine("mac").credential,
            },
        )
        .unwrap();
    connected(&first, &paired);
    is_held_as_the_same_engine(&first, &ssh, route);
    first.finish();

    // The paired route is first: the ssh route that answers with its engine is closed.
    let mut second = session("paired-first", &["a-box"]);
    let paired = second
        .set
        .add(
            "mac",
            Route::Paired {
                credential: paired_engine("mac").credential,
            },
        )
        .unwrap();
    connected(&second, &paired);
    let ssh = second.add("a-box");
    ssh_is_closed_as_the_same_engine(&second, &ssh, "mac");

    // The paired one is taken out: the ssh route is the way to that engine.
    assert_eq!(second.set.finish_remove(&paired), Removal::Removed);
    let mut route = FakeEngine::greeting(second.pipes[0].open(), "mac");
    route.handshake();
    connected(&second, &ssh);
    second.finish();
}

#[test]
fn adding_an_unreachable_paired_route_displaces_an_ssh_route_to_the_same_engine_at_once() {
    let mut session = session("paired-dead-over-ssh", &["a-box"]);
    let ssh = session.add("a-box");
    let mut route = FakeEngine::greeting(session.pipes[0].open(), "mac");
    route.handshake();
    connected(&session, &ssh);
    let paired = session.add_paired("mac", dead_credential("mac"));
    is_held_as_the_same_engine(&session, &ssh, route);
    assert!(session.set.computers(&ssh).source.is_none());
    assert!(session.set.computers(&paired).source.is_some());

    // The paired one is taken out again: the ssh route is the way to that engine.
    assert_eq!(session.set.finish_remove(&paired), Removal::Removed);
    let mut route = FakeEngine::greeting(session.pipes[0].open(), "mac");
    route.handshake();
    connected(&session, &ssh);
    session.finish();
}

#[test]
fn the_local_engine_wins_over_a_paired_route_that_was_connected_first() {
    let mut session = session("paired-local", &[]);
    let paired = session.add_paired("mac", paired_engine("mac").credential);
    connected(&session, &paired);
    let _local = local_answers_as(&session, "mac");
    wait_for(&session.events(&paired), |e| {
        matches!(e, Event::Held(Held::SameEngine))
    });
    session.finish();
}

#[test]
fn removing_a_paired_machine_revokes_this_computers_device_there_first() {
    let mut session = session("paired-revoke", &[]);
    let engine = paired_engine("mac");
    let paired = session.add_paired("mac", engine.credential);
    connected(&session, &paired);
    assert_eq!(session.set.remove(&paired), Removal::Removed);
    let revoke = engine.asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(revoke["params"]["deviceId"], DEVICE_ID);
    assert!(session.set.saved().is_empty());
    session.finish();
}

#[test]
fn a_paired_machine_whose_removal_did_not_happen_is_dialled_again() {
    let (session, paired, _asked) = connected_to("paired-kept", Revoke::Fails);
    let (engine, _) = session.set.prepare_revoke(&paired).unwrap();
    // The connection ends meanwhile, and nothing is dialled until the machine is kept.
    engine.resync();
    std::thread::sleep(Duration::from_millis(300));
    while let Ok(event) = session.events(&paired).try_recv() {
        assert!(!matches!(
            event,
            Event::Connected(_) | Event::Disconnected(_)
        ));
    }
    session.set.keep(&paired);
    connected(&session, &paired);
    session.finish();
}

#[test]
fn a_paired_machine_that_cannot_be_reached_is_forgotten_and_still_listed_there() {
    let mut session = session("paired-dead", &[]);
    let paired = session.add_paired("mac", dead_credential("mac"));
    assert_eq!(session.set.remove(&paired), Removal::StillListed);
    assert!(session.set.machine(&paired).is_none() && session.set.saved().is_empty());
    session.finish();
}

/// A session with one paired machine, connected, whose engine ends a self-revocation as `revoke`
/// says, and the requests that engine gets.
fn connected_to(
    name: &str,
    revoke: Revoke,
) -> (
    Session,
    MachineId,
    std::sync::mpsc::Receiver<serde_json::Value>,
) {
    let mut session = session(name, &[]);
    let engine = paired_engine_that("mac", revoke);
    let paired = session.add_paired("mac", engine.credential);
    connected(&session, &paired);
    (session, paired, engine.asked)
}

/// Removes a paired machine whose engine ends a self-revocation as `revoke` says.
fn removal_with(name: &str, revoke: Revoke) -> (Removal, serde_json::Value) {
    let (mut session, paired, asked) = connected_to(name, revoke);
    let removal = session.set.remove(&paired);
    let revoke = asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(session.set.saved().is_empty());
    session.finish();
    (removal, revoke)
}

#[test]
fn an_engine_that_closes_before_it_answers_has_still_revoked_the_device() {
    // The connection ends with the request written; the next `hello` is refused as `unauthorized`.
    let (removal, revoke) = removal_with("paired-closes-first", Revoke::ClosesFirst);
    assert_eq!(removal, Removal::Removed);
    assert_eq!(revoke["params"]["deviceId"], DEVICE_ID);
}

#[test]
fn an_engine_that_closes_before_it_answers_and_is_gone_for_the_next_dial_leaves_the_device_listed()
{
    let (removal, revoke) = removal_with("paired-gone", Revoke::ClosesFirstAndGoesAway);
    assert_eq!(removal, Removal::StillListed);
    assert_eq!(revoke["params"]["deviceId"], DEVICE_ID);
}

#[test]
fn an_engine_that_answers_with_an_error_leaves_the_device_listed() {
    let (removal, _) = removal_with("paired-error", Revoke::Fails);
    assert_eq!(removal, Removal::StillListed);
}

#[test]
fn the_local_engine_is_not_a_machine_that_is_removed() {
    let mut session = session("paired-local-removal", &[]);
    assert_eq!(
        session.set.remove(&MachineId::local()),
        Removal::NotRemovable
    );
    assert!(session.set.machine(&MachineId::local()).is_some());
    session.finish();
}

/// The reason of the next end of the route that this machine's events tell.
fn route_ended(session: &Session, id: &MachineId) -> Reason {
    let Event::RouteEnded(end) =
        wait_for(&session.events(id), |e| matches!(e, Event::RouteEnded(_)))
    else {
        unreachable!("waited for a route that ended");
    };
    end.reason
}

#[test]
fn a_machine_that_revoked_this_computer_says_so_and_is_not_dialled_again() {
    let mut session = session("paired-revoked", &[]);
    let engine = paired_engine_that("mac", Revoke::ClosesFirst);
    let paired = session.add_paired("mac", engine.credential);
    connected(&session, &paired);
    // The device is revoked there while it is connected: the line ends, and the next `hello` is
    // refused as `unauthorized`.
    let machine = session.set.machine(&paired).unwrap();
    let revoke = Request::DeviceRevoke(DeviceRevokeParams {
        device_id: DEVICE_ID.to_owned(),
        idempotency_key: "k".to_owned(),
    });
    assert!(machine.engine.ask(&revoke, Duration::from_secs(5)).is_err());
    assert_eq!(route_ended(&session, &paired), Reason::Ended);
    assert_eq!(route_ended(&session, &paired), Reason::Revoked);
    assert!(!Reason::Revoked.retried_by_timer());
    // Nothing dials it again: the person pairs again.
    std::thread::sleep(Duration::from_millis(2500));
    let events = session.events(&paired);
    assert!(
        !std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, Event::RouteEnded(_)))
    );
    session.finish();
}

#[test]
fn a_machine_at_its_connection_limit_is_dialled_again_with_waits_that_grow() {
    let mut session = session("paired-limit", &[]);
    let engine = paired_engine_refusing("mac", ErrorKind::ConnectionLimitReached);
    let paired = session.add_paired("mac", engine.credential);
    let events = session.events(&paired);
    let mut ends = Vec::new();
    for _ in 0..3 {
        let end = wait_for(&events, |event| matches!(event, Event::RouteEnded(_)));
        let Event::RouteEnded(end) = end else {
            unreachable!("waited for a route that ended");
        };
        assert_eq!(end.reason, Reason::ConnectionLimit);
        ends.push(Instant::now());
        // The person reads the shared words, not the engine's, and is not told to pair again.
        let told = wait_for(&events, |event| matches!(event, Event::Disconnected(_)));
        assert!(
            matches!(told, Event::Disconnected(words) if words == client_policy::DEVICE_CONNECTION_LIMIT)
        );
    }
    // A refusal is no connection: the second wait is the doubled one, not the first over again.
    let first = Duration::from_millis(client_policy::RECONNECT_DELAY_MS);
    assert!(
        ends[2] - ends[1] >= first * 2 - Duration::from_millis(100),
        "{ends:?}"
    );
    session.finish();
}

/// A machine paired with `engine`, whose route ends twice as "not the paired engine": the timer
/// dials it again, nothing waits for the person.
fn is_not_the_paired_engine_and_is_dialled_again(name: &str, engine: paired_engine::Paired) {
    let mut session = session(name, &[]);
    let paired = session.add_paired("mac", engine.credential);
    assert_eq!(route_ended(&session, &paired), Reason::NotPairedEngine);
    assert_eq!(route_ended(&session, &paired), Reason::NotPairedEngine);
    assert!(Reason::NotPairedEngine.retried_by_timer());
    session.finish();
}

#[test]
fn an_engine_that_is_not_the_paired_one_is_said_so_and_dialled_again_by_the_timer() {
    is_not_the_paired_engine_and_is_dialled_again("paired-impostor", impostor("mac"));
}

#[test]
fn an_address_that_answers_as_another_engine_is_not_the_paired_one_and_is_dialled_again() {
    // The address was handed to another engine: it greets with an id the pairing did not name.
    is_not_the_paired_engine_and_is_dialled_again(
        "paired-reused-address",
        greeting_as("mac", "someone-else"),
    );
}

#[test]
fn removing_a_machine_that_asks_for_a_code_warns_that_it_cannot_pair_again_that_day() {
    let mut session = session("paired-warning", &[]);
    let asking = paired_engine_asking_for_a_code("mac");
    let asking = session.add_paired("mac", asking.credential);
    let plain = paired_engine("other");
    let plain = session.add_paired("other", plain.credential);
    connected(&session, &asking);
    connected(&session, &plain);
    assert_eq!(
        session.set.removal_warning(&asking),
        Some(client_policy::MACHINE_REMOVE_WAITS_A_DAY)
    );
    assert_eq!(session.set.removal_warning(&plain), None);
    // The engine of this computer is not removed, so nothing is said of it.
    assert_eq!(session.set.removal_warning(&MachineId::local()), None);
    session.finish();
}

#[test]
fn pairing_with_a_second_machine_keeps_the_first_and_each_keeps_its_own_credential() {
    let mut session = session("paired-two", &[]);
    let (mac, box_) = (paired_engine("mac"), paired_engine("box"));
    let first = session.add_paired("mac", mac.credential.clone());
    let second = session.add_paired("box", box_.credential.clone());
    connected(&session, &first);
    connected(&session, &second);
    let credentials = |set: &soyeht_client::machines::Set| -> Vec<_> {
        set.saved()
            .into_iter()
            .map(|record| match record.route {
                Route::Paired { credential } => (record.id, credential),
                Route::Ssh { .. } => panic!("a paired machine"),
            })
            .collect()
    };
    let before = credentials(&session.set);
    assert_eq!(
        before,
        [(first, mac.credential), (second, box_.credential)],
        "each machine has the credential its own pairing made"
    );
    // A restart reads both back, from the file only this account reads.
    let Session {
        set,
        directory,
        ssh,
        ..
    } = session;
    drop(set);
    let socket = directory.join("e.sock");
    let reopened = soyeht_client::machines::Set::open_with(
        socket,
        soyeht_client::autostart::Autostart::Off,
        None,
        ssh.program.clone(),
    );
    assert_eq!(credentials(&reopened), before);
    drop(reopened);
    std::fs::remove_dir_all(&ssh.directory).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
}

fn saved_ids(directory: &std::path::Path) -> Vec<MachineId> {
    soyeht_client::machines::Saved::load(directory)
        .machines
        .into_iter()
        .map(|record| record.id)
        .collect()
}

fn silent_credential(name: &str) -> (TcpListener, soyeht_client::device::Credential) {
    let silent = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut said_nothing: serde_json::Value =
        serde_json::from_str(&dead_credential(name).to_json().unwrap()).unwrap();
    said_nothing["address"] = silent.local_addr().unwrap().to_string().into();
    let credential =
        soyeht_client::device::Credential::from_json(&said_nothing.to_string()).unwrap();
    (silent, credential)
}

/// An uninstall that deletes the data takes this computer off every paired machine that answers,
/// all at once and in no more than the deadline: one that does not answer stays saved, which the
/// command line names.
#[test]
fn leaving_revokes_on_the_machines_that_answer_and_keeps_the_others() {
    // Its `ssh` ends at once: one that waited for pipes nobody opens would outlive the test.
    let mut session = session("paired-leave", &[]);
    let ssh = session.add("a-box");
    let answers = session.add_paired("studio", paired_engine("studio").credential);
    connected(&session, &answers);
    // Nothing listens at one address, and something that says nothing is at the other.
    let gone = session.add_paired("nas", dead_credential("nas"));
    let (_silent, said_nothing) = silent_credential("mini");
    let silent_one = session.add_paired("mini", said_nothing);
    let Session {
        set,
        directory,
        ssh: program,
        ..
    } = session;
    drop(set);

    let within = Duration::from_secs(2);
    let started = Instant::now();
    soyeht_client::machines::leave_paired(&directory, within);
    // Its own deadline, not the sum of the ones of each request.
    assert!(started.elapsed() < within * 2, "{:?}", started.elapsed());
    assert_eq!(saved_ids(&directory), [ssh, gone, silent_one]);
    std::fs::remove_dir_all(&program.directory).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn leaving_preserves_a_machine_added_while_revoking() {
    let mut session = session("paired-leave-concurrent", &[]);
    let answers = session.add_paired("studio", paired_engine("studio").credential);
    connected(&session, &answers);
    let (_silent, said_nothing) = silent_credential("mini");
    let silent_one = session.add_paired("mini", said_nothing);
    let Session {
        mut set,
        directory,
        ssh: program,
        ..
    } = session;
    let dir_for_leave = directory.clone();
    let leave = std::thread::spawn(move || {
        soyeht_client::machines::leave_paired(&dir_for_leave, Duration::from_millis(400));
    });
    std::thread::sleep(Duration::from_millis(100));
    let target = soyeht_client::machines::Target::parse("added-box").unwrap();
    let added = set.add("added", Route::Ssh { target }).unwrap();
    leave.join().unwrap();
    drop(set);
    assert_eq!(saved_ids(&directory), [silent_one, added]);
    std::fs::remove_dir_all(&program.directory).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
}

/// Makes the file the machines are written to unwritable: a folder with something in it is in its
/// place, so the write that replaces it fails.
fn make_saving_fail(session: &Session) {
    let file = session.directory.join("machines.json");
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir_all(file.join("blocked")).unwrap();
}

#[test]
fn a_machine_that_could_not_be_saved_is_said_so_by_add_and_a_removal_that_worked_leaves_no_words_of_the_list()
 {
    let mut session = session("paired-unsaved", &[]);
    make_saving_fail(&session);
    let engine = paired_engine("mac");
    // `add` says the machine is running for this session only.
    let added = session.set.add(
        "mac",
        Route::Paired {
            credential: engine.credential,
        },
    );
    assert!(matches!(added, Err(NotAdded::Unsaved(_))), "{added:?}");
    // What the person is told when the machine was taken out again and the device was revoked.
    let words = NotKept {
        cause: Cause::NotSaved,
        removal: Removal::Removed,
    }
    .words();
    assert_eq!(words, client_policy::MACHINE_NOT_SAVED);
    session.finish();
}

#[test]
fn a_machine_that_could_not_be_saved_and_cannot_be_reached_to_revoke_says_it_stays_listed() {
    let mut session = session("paired-unsaved-gone", &[]);
    make_saving_fail(&session);
    let Err(not_kept) = session.set.keep_paired("gone", dead_credential("gone")) else {
        panic!("a machine that could not be saved was kept");
    };
    assert_eq!(not_kept.removal, Removal::StillListed);
    assert_eq!(
        not_kept.words(),
        format!(
            "{} {}",
            client_policy::MACHINE_NOT_SAVED,
            client_policy::MACHINE_REMOVE_STILL_LISTED
        )
    );
    session.finish();
}

#[test]
fn a_pairing_that_is_saved_is_kept() {
    let mut session = session("paired-saved", &[]);
    let engine = paired_engine("mac");
    let id = session.set.keep_paired("mac", engine.credential).unwrap();
    assert_eq!(session.set.saved().len(), 1);
    assert_eq!(session.set.saved()[0].id, id);
    session.finish();
}

#[test]
fn an_engine_that_greets_as_another_machine_gets_no_credential_of_that_one_or_of_this() {
    let mut session = session("paired-greets-as", &[]);
    let other = paired_engine("box");
    let other_id = other.credential.engine_id().to_owned();
    // The engine at the address of "mac" says it is "box", for which this computer has a
    // credential too: nothing it says picks a credential, and none is sent.
    let liar = greeting_as("mac", &other_id);
    let hellos = liar.hellos;
    let paired = session.add_paired("mac", liar.credential);
    session.add_paired("box", other.credential);
    // The route ends, held or refused, and never connects.
    let events = session.events(&paired);
    wait_for(&events, |e| matches!(e, Event::RouteEnded(_)));
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, Event::Connected(_)))
    );
    // The client sent no `hello`, which would carry the token of a credential.
    assert!(hellos.recv_timeout(Duration::from_millis(300)).is_err());
    session.finish();
}

/// A pairing link that names the engine `engine_id` at the address of `listener`.
fn link_to(engine_id: &str, listener: &TcpListener) -> String {
    let key = ed25519_dalek::SigningKey::from_bytes(&[0x11; 32]);
    pairing_link::uri(
        engine_id,
        &listener.local_addr().unwrap().to_string(),
        &"A".repeat(limits::PAIRING_CODE_CHARS),
        &pairing_link::key_text(key.verifying_key().as_bytes()),
    )
}

fn pair(session: &Session, link: &str) -> soyeht_client::Result<soyeht_client::device::Credential> {
    session
        .set
        .pairing()
        .pair(link, "Studio", &mut |_| {}, &Cancel::default())
}

const LOCAL_ENGINE: &str = "1a1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b";
const PAIRED_ENGINE: &str = "2b1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b";
const SSH_ENGINE: &str = "3c1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b";

#[test]
fn a_pairing_with_this_computers_own_engine_or_a_paired_machine_is_refused_before_anything_is_sent()
{
    let mut session = session("pair-self", &[]);
    let _local = local_answers_as(&session, LOCAL_ENGINE);
    session.add_paired("mac", paired_engine(PAIRED_ENGINE).credential);
    for engine_id in [LOCAL_ENGINE, PAIRED_ENGINE] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let link = link_to(engine_id, &listener);
        // Whatever dials is accepted and dropped, so that a pairing that did start would end.
        let (dialled, dials) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while listener.accept().is_ok() {
                if dialled.send(()).is_err() {
                    return;
                }
            }
        });
        let refused = pair(&session, &link);
        assert!(
            matches!(&refused, Err(Error::NotOffered(words))
                if *words == client_policy::MACHINE_SAME_ENGINE),
            "{engine_id}: {refused:?}"
        );
        assert!(dials.recv_timeout(Duration::from_millis(300)).is_err());
    }
    session.finish();
}

#[test]
fn an_engine_that_only_an_ssh_route_claims_is_still_paired_with() {
    let mut session = session("pair-over-ssh", &["a-box"]);
    let ssh = session.add("a-box");
    let mut route = FakeEngine::greeting(session.pipes[0].open(), SSH_ENGINE);
    route.handshake();
    connected(&session, &ssh);
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let link = link_to(SSH_ENGINE, &listener);
    let (dialled, dials) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // One connection is taken and dropped; the pairing then fails on its own.
        if listener.accept().is_ok() {
            // ignored: a test that no longer listens has nothing to be told.
            let _ = dialled.send(());
        }
    });
    let failed = pair(&session, &link);
    assert!(
        failed.is_err() && !matches!(failed, Err(Error::NotOffered(_))),
        "{failed:?}"
    );
    dials.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(route);
    session.finish();
}

#[test]
fn a_machine_that_could_not_be_saved_has_this_computers_device_revoked_on_its_engine() {
    let mut session = session("paired-unsaved-revoked", &[]);
    make_saving_fail(&session);
    let engine = paired_engine("mac");
    let Err(not_kept) = session.set.keep_paired("mac", engine.credential) else {
        panic!("a machine that could not be saved was kept");
    };
    assert_eq!(not_kept.removal, Removal::Removed);
    assert_eq!(not_kept.words(), client_policy::MACHINE_NOT_SAVED);
    let revoke = engine.asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(revoke["method"], method::DEVICE_REVOKE);
    assert_eq!(revoke["params"]["deviceId"], DEVICE_ID);
    assert!(session.set.saved().is_empty() && session.set.machines().len() == 1);
    session.finish();
}

/// Every event still to come: the channel closes once every thread of the engine has ended.
fn all_until_closed(events: &async_channel::Receiver<Event>) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut told = Vec::new();
    loop {
        match events.try_recv() {
            Ok(event) => told.push(event),
            Err(error) if error.is_closed() => return told,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
        assert!(
            Instant::now() < deadline,
            "the engine did not end: {told:?}"
        );
    }
}

#[test]
fn a_machine_being_removed_says_nothing_of_the_connection_the_removal_ends() {
    for (name, revoke) in [
        ("paired-quiet", Revoke::AnswersThenCloses),
        ("paired-quiet-closed", Revoke::ClosesFirst),
    ] {
        let (mut session, paired, _asked) = connected_to(name, revoke);
        let events = session.events(&paired);
        assert_eq!(session.set.remove(&paired), Removal::Removed);
        let told: Vec<Event> = all_until_closed(&events)
            .into_iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::RouteEnded(_) | Event::Problem { .. } | Event::Disconnected(_)
                )
            })
            .collect();
        assert!(told.is_empty(), "{name}: {told:?}");
        session.finish();
    }
}

/// Keeps the machine of a pairing of `paired` that the client may not keep any more: it is
/// refused as the same engine, its device is revoked there and `kept` machines stay.
fn is_not_kept_as_the_same_engine(
    session: &mut Session,
    paired: paired_engine::Paired,
    kept: usize,
) {
    let Err(not_kept) = session.set.keep_paired("again", paired.credential) else {
        panic!("a second route to one engine was kept");
    };
    assert_eq!(
        (not_kept.cause, not_kept.removal),
        (Cause::SameEngine, Removal::Removed)
    );
    assert_eq!(not_kept.words(), client_policy::MACHINE_SAME_ENGINE);
    let revoke = paired.asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(revoke["method"], method::DEVICE_REVOKE);
    assert_eq!(session.set.saved().len(), kept);
    assert_eq!(session.set.machines().len(), kept + 1);
}

#[test]
fn a_local_engine_that_connects_while_the_pairing_waits_is_caught_when_the_machine_is_kept() {
    let mut session = session("pair-then-local", &[]);
    // The pairing began while the local engine had not connected, so nothing refused it.
    let paired = paired_engine(LOCAL_ENGINE);
    let _local = local_answers_as(&session, LOCAL_ENGINE);
    is_not_kept_as_the_same_engine(&mut session, paired, 0);
    session.finish();
}

#[test]
fn of_two_pairings_of_one_engine_the_second_is_not_kept() {
    let mut session = session("pair-twice", &[]);
    // Both passed the check before either was kept.
    let (first, second) = (paired_engine(PAIRED_ENGINE), paired_engine(PAIRED_ENGINE));
    let credential = first.credential.clone();
    session.set.keep_paired("mac", first.credential).unwrap();
    is_not_kept_as_the_same_engine(&mut session, second, 1);
    // `add` of a paired route checks the same, and the very access that is kept is not revoked.
    let added = session.set.add("mac", Route::Paired { credential });
    assert_eq!(added, Err(NotAdded::SameEngine(Removal::Removed)));
    assert!(
        first
            .asked
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    );
    assert_eq!(session.set.saved().len(), 1);
    session.finish();
}
