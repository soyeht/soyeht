//! Who may talk to the supervisor, and which generation takes it over (ADR 0160): a process that
//! cannot read the secret file is refused before it can start or read anything, a refused hello
//! leaves the live engine and the registry as they were, and a generation lower than the recorded
//! one is refused however far a higher one jumps. The restarts that the real engine goes through
//! still reconnect.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_platform::local::{Stream, connect, connect_proved, pair};
use soyeht_protocol::frame::write_json;
use soyeht_ptyd::{
    Error,
    client::{Client, Watcher},
    wire::*,
    wire_kind,
};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

mod support;
use support::*;

const QUIET: Duration = Duration::from_millis(600);

fn socket(daemon: &Daemon) -> PathBuf {
    daemon.directory.join("ptyd.sock")
}

fn registry(daemon: &Daemon) -> Vec<u8> {
    fs::read(daemon.directory.join("ptyd-registry.json")).unwrap()
}

fn recorded_generation(daemon: &Daemon) -> u64 {
    let registry: serde_json::Value = serde_json::from_slice(&registry(daemon)).unwrap();
    registry["engine_generation"].as_u64().unwrap()
}

fn hello(generation: u64) -> Request {
    Request::Hello {
        version: VERSION,
        engine_generation: generation,
        role: Role::Request,
    }
}

/// A command that leaves `marker` behind when something runs it.
fn touch(daemon: &Daemon, marker: &Path) -> Spawn {
    Spawn {
        argv: vec![
            "/bin/sh".into(),
            "-c".into(),
            format!("touch {}", marker.display()),
        ],
        ..daemon.shell()
    }
}

/// Everything the supervisor says to a connection until it closes it or `QUIET` passes.
fn heard(mut stream: Stream) -> Vec<u8> {
    // The supervisor may have hung up already, and macOS then refuses to set a timeout (EINVAL).
    // Such a connection is read without one, which cannot block: a read that would block shows
    // a live connection, where the refusal is a failure.
    let refused = stream.set_read_timeout(Some(QUIET)).err();
    if refused.is_some() {
        stream.set_nonblocking(true).unwrap();
    }
    let mut heard = Vec::new();
    // A reset is as good as a close: the supervisor said nothing and ended the connection.
    let end = stream.read_to_end(&mut heard);
    if let Some(refused) = refused {
        assert!(
            !matches!(&end, Err(error) if error.kind() == ErrorKind::WouldBlock),
            "no timeout on a live connection: {refused}"
        );
    }
    heard
}

/// A connection that followed the exchange and sent a proof made without the secret.
fn forge(daemon: &Daemon) -> Stream {
    let mut forger = connect(&socket(daemon)).unwrap();
    forger
        .set_read_timeout(Some(ASYNC_ASSERTION_TIMEOUT))
        .unwrap();
    forger.write_all(&[0; 32]).unwrap();
    let mut reply = [0; 64];
    forger.read_exact(&mut reply).unwrap();
    forger.write_all(&[7; 32]).unwrap();
    forger
}

/// Writes to `stream` until it takes no more.
fn fill(mut stream: &Stream) {
    stream.set_nonblocking(true).unwrap();
    for piece in [&[b'\n'; 1024][..], b"\n"] {
        while stream.write(piece).is_ok() {}
    }
    stream.set_nonblocking(false).unwrap();
}

/// Whether the supervisor has said nothing to `stream` and has not ended it.
fn is_open(mut stream: &Stream) -> bool {
    stream.set_nonblocking(true).unwrap();
    matches!(stream.read(&mut [0; 1]), Err(error) if error.kind() == ErrorKind::WouldBlock)
}

fn assert_still_serving(client: &mut Client) {
    assert!(matches!(
        client.request(Request::List).unwrap(),
        Response::Instances(_)
    ));
}

#[test]
fn what_was_said_before_a_hang_up_is_heard_after_it() {
    let (listening, mut speaking) = pair().unwrap();
    speaking.write_all(b"said").unwrap();
    drop(speaking);
    assert_eq!(heard(listening), b"said");
}

#[test]
fn a_process_without_the_secret_is_refused_before_it_can_start_or_read_anything() {
    let (daemon, mut engine) = Daemon::start();
    let own = spawn(&mut engine, daemon.shell());
    let marker = daemon.directory.join("intruder-ran");

    // It reaches the socket, which is open to the user, and speaks the protocol from the first
    // frame: a hello that would take over, a command to run and a read of the engine's terminal.
    let mut intruder = connect(&socket(&daemon)).unwrap();
    for request in [
        hello(2),
        Request::Spawn(touch(&daemon, &marker)),
        Request::Drain {
            instance_id: own.instance_id.clone(),
            from_seq: 0,
        },
    ] {
        // The supervisor may have hung up already.
        drop(write_json(&mut intruder, &request));
    }

    // What a listener says to a nonce, which it takes the first bytes for: its own nonce and its
    // proof, which tell a stranger nothing. Never a welcome or a list.
    let answer = heard(intruder);
    assert!(answer.len() <= 64, "the supervisor said more: {answer:?}");
    thread::sleep(QUIET);
    assert!(!marker.exists(), "a command of the intruder ran");
    // The engine was not touched, and the intruder is not in the list.
    assert_still_serving(&mut engine);
    let Response::Instances(instances) = engine.request(Request::List).unwrap() else {
        panic!("not a list");
    };
    assert_eq!(instances.len(), 1);
    assert_eq!(recorded_generation(&daemon), 1);
}

#[test]
fn a_wrong_proof_changes_nothing_and_does_not_close_the_live_engine() {
    let (daemon, mut engine) = Daemon::start();
    let own = spawn(&mut engine, daemon.shell());
    let before = registry(&daemon);

    // It follows the exchange and answers with a proof made under a secret of its own, then
    // sends the hello that would raise the generation.
    let mut forger = forge(&daemon);
    drop(write_json(&mut forger, &hello(2)));
    assert!(heard(forger).is_empty(), "the supervisor answered");

    // The client's own code with a secret file that is not this supervisor's: the supervisor
    // proves nothing under that secret, so the client refuses it (a request and a watch), and
    // the live connection is not closed.
    let secret = daemon.directory.join("ptyd.sock.secret");
    let real = fs::read(&secret).unwrap();
    fs::write(
        &secret,
        real.iter().map(|byte| byte ^ 1).collect::<Vec<_>>(),
    )
    .unwrap();
    fs::set_permissions(&secret, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    assert!(Client::connect(&socket(&daemon), 2).is_err());
    assert!(Watcher::connect(&socket(&daemon), 1).is_err());
    fs::write(&secret, &real).unwrap();
    fs::set_permissions(&secret, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();

    assert_eq!(registry(&daemon), before);
    assert_still_serving(&mut engine);
    // The engine's terminal still takes input.
    input(&mut engine, &own.instance_id, "printf alive\n");
    let mut offset = 0;
    wait_text(&mut engine, &own.instance_id, &mut offset, "alive");
}

/// The threads and the descriptors of the supervisor, where the system lists them.
fn held(daemon: &Daemon) -> Option<[usize; 2]> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let process = PathBuf::from(format!("/proc/{}", daemon.child.id()));
    Some(["task", "fd"].map(|list| fs::read_dir(process.join(list)).unwrap().count()))
}

/// Whoever reads the supervisor's log may be slow, or stopped. That keeps no refused peer
/// connected, holds no thread and no descriptor for each, and does not keep the engine out.
#[test]
fn peers_are_ended_and_the_engine_is_served_while_the_log_takes_nothing() {
    const PEERS: usize = 64;
    let (log, _never_read) = pair().unwrap();
    let directory = soyeht_platform::testing::scratch_dir("stalled-log");
    let child = Daemon::command(&directory)
        .stderr(Stdio::from(OwnedFd::from(log.try_clone().unwrap())))
        .spawn()
        .unwrap();
    let daemon = Daemon { child, directory };
    let mut engine = daemon.connect(1);
    fill(&log);
    let before = held(&daemon);

    for _ in 0..PEERS {
        // One peer with a wrong proof, and one that proved and then says what is no request.
        let mut proved = connect_proved(&socket(&daemon)).unwrap();
        proved
            .set_read_timeout(Some(ASYNC_ASSERTION_TIMEOUT))
            .unwrap();
        proved.write_all(&[1, 0, 0, 0, 2, b'{', b'}']).unwrap();
        for mut peer in [forge(&daemon), proved] {
            // A timeout is the supervisor holding on to the connection. A reset is an end.
            let end = peer.read_to_end(&mut Vec::new());
            assert!(
                !matches!(&end, Err(error) if error.kind() == ErrorKind::WouldBlock),
                "a connection was not ended in {ASYNC_ASSERTION_TIMEOUT:?}"
            );
        }
    }
    if let Some([threads, descriptors]) = before {
        // One thread waits for the log with each of the two events, whatever the number of peers.
        eventually("the supervisor holds on to peers it has ended", || {
            held(&daemon).is_some_and(|now| now[0] <= threads + 2 && now[1] <= descriptors)
        });
    }
    assert_still_serving(&mut engine);
    assert_still_serving(&mut daemon.connect(2));
}

/// The engine does not wait its turn behind peers that prove nothing. The order says so, not a
/// clock: it is welcomed while every one of them is still in its own exchange. A supervisor that
/// examined them one after another would end the last of them first, each time; a machine that is
/// too slow for one attempt gets another.
#[test]
fn the_engine_is_welcomed_while_peers_that_prove_nothing_hold_their_connections() {
    const SILENT: usize = 64;
    let (daemon, engine) = Daemon::start();
    drop(engine);
    let mut generation = 1;
    eventually("the engine waited for peers that proved nothing", || {
        let silent: Vec<Stream> = (0..SILENT)
            .map(|_| connect(&socket(&daemon)).unwrap())
            .collect();
        generation += 1;
        let mut engine = daemon.connect(generation);
        let in_the_way = silent.iter().filter(|peer| is_open(peer)).count();
        assert_still_serving(&mut engine);
        in_the_way == SILENT
    });
}

#[test]
fn an_engine_that_crash_looped_past_any_number_of_starts_takes_over_and_a_stale_one_is_refused() {
    let (daemon, mut engine) = Daemon::start();
    let recorded = recorded_generation(&daemon);

    // The engine takes its number at each start, before it reaches the supervisor, so a crash
    // loop leaves a gap of any size between the recorded number and the next good engine's.
    let mut newer = daemon.connect(recorded + 1000);
    assert_eq!(recorded_generation(&daemon), recorded + 1000);
    assert_still_serving(&mut newer);
    assert!(engine.request(Request::List).is_err());

    // The old engine, and any lower number, is refused as stale for a request and a watch,
    // and nothing is saved or closed.
    let before = registry(&daemon);
    for generation in [recorded, recorded + 999] {
        match Client::connect(&socket(&daemon), generation) {
            Err(Error::Remote { kind, .. }) => assert_eq!(kind, wire_kind::STALE_ENGINE_GENERATION),
            other => panic!("generation {generation}: {:?}", other.err()),
        }
        assert!(matches!(
            Watcher::connect(&socket(&daemon), generation),
            Err(Error::Remote { ref kind, .. }) if kind == wire_kind::STALE_ENGINE_GENERATION
        ));
        assert_eq!(registry(&daemon), before);
        assert_still_serving(&mut newer);
    }
}

#[test]
fn a_supervisor_with_no_recorded_engine_takes_any_first_number() {
    let (mut daemon, first) = Daemon::start();
    drop(first);
    // Starting over: a registry that recorded no engine has nothing to be ahead of.
    daemon.child.kill().unwrap();
    daemon.child.wait().unwrap();
    fs::remove_file(daemon.directory.join("ptyd-registry.json")).unwrap();
    daemon.child = Daemon::launch(&daemon.directory);
    let mut engine = daemon.connect(500);
    assert_still_serving(&mut engine);
    assert_eq!(recorded_generation(&daemon), 500);
}

#[test]
fn the_engine_reconnects_after_a_restart_of_the_supervisor_and_of_itself() {
    let (mut daemon, engine) = Daemon::start();
    let secret = daemon.directory.join("ptyd.sock.secret");
    let first_secret = fs::read(&secret).unwrap();
    assert_eq!(
        fs::metadata(&secret).unwrap().permissions().mode_bits(),
        0o600
    );

    // The engine restarts: it presents the next number, as its database gives it.
    drop(engine);
    let mut engine = daemon.connect(2);
    assert_still_serving(&mut engine);

    // The supervisor restarts: it kills nothing it was not asked to, writes a new secret, and
    // the engine, which reads the file at each connection, is let in without being told.
    drop(engine);
    daemon.child.kill().unwrap();
    daemon.child.wait().unwrap();
    daemon.child = Daemon::launch(&daemon.directory);
    let deadline = Instant::now() + ASYNC_ASSERTION_TIMEOUT;
    while fs::read(&secret).is_ok_and(|current| current == first_secret) {
        assert!(Instant::now() < deadline, "no new secret");
        thread::sleep(Duration::from_millis(10));
    }
    let mut engine = daemon.connect(3);
    assert_still_serving(&mut engine);
    assert_eq!(recorded_generation(&daemon), 3);
}

trait ModeBits {
    fn mode_bits(&self) -> u32;
}

impl ModeBits for fs::Permissions {
    fn mode_bits(&self) -> u32 {
        std::os::unix::fs::PermissionsExt::mode(self) & 0o777
    }
}
