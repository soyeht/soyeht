use super::*;
use serde_json::Value;
use soyeht_platform::{
    local::{Listener, pair},
    testing::scratch_dir,
};
use soyeht_protocol::profile::ENGINE_SOCKET;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

const ROUTE: &str = include_str!("../../../../contracts/vectors/ssh-route.json");
/// What the engine sends: a frame header, a line feed and bytes that are no text.
const FROM_ENGINE: &[u8] = b"\x01\x00\x00\x00\x05\n\xff\x00hi";

/// An engine's endpoint in `directory`: it sends [`FROM_ENGINE`] to the first connection, reads
/// `expected` bytes from it, returns them and ends the connection.
fn engine(directory: &Path, expected: usize) -> JoinHandle<Vec<u8>> {
    let listener = Listener::bind(&directory.join(ENGINE_SOCKET)).unwrap();
    std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap();
        stream.write_all(FROM_ENGINE).unwrap();
        let mut read = vec![0; expected];
        stream.read_exact(&mut read).unwrap();
        read
    })
}

/// A service manager that answers `started`, once it is let go when it has a `gate`, and starts an
/// engine in `engine` when it has one.
struct Fake {
    started: Started,
    engine: Option<PathBuf>,
    gate: Option<Mutex<mpsc::Receiver<()>>>,
    asked: AtomicU32,
    answered: AtomicU32,
}

impl Fake {
    fn answering(started: Started, engine: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            started,
            engine,
            gate: None,
            asked: AtomicU32::new(0),
            answered: AtomicU32::new(0),
        })
    }
}

impl Services for Fake {
    fn start(&self) -> Started {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            // A timeout only ends the wait of a test that failed.
            gate.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(30))
                .ok();
        }
        self.answered.fetch_add(1, Ordering::SeqCst);
        if let Some(directory) = &self.engine {
            engine(directory, 0);
        }
        self.started
    }
}

/// One run of the bridge for a client that types `typed` and stays until the engine ends.
fn run(directory: &Path, services: Option<&Arc<Fake>>, typed: &[u8]) -> (End, Vec<u8>) {
    let (mut client, input) = pair().unwrap();
    client.write_all(typed).unwrap();
    let mut output = Vec::new();
    let bridge = Bridge {
        endpoint: &directory.join(ENGINE_SOCKET),
        directory,
        services: services.map(|services| Arc::clone(services) as Arc<dyn Services>),
        wait: Duration::from_millis(300),
    };
    let end = bridge.run(input, &mut output);
    drop(client);
    (end, output)
}

#[test]
fn the_greeting_is_a_line_of_its_own_and_every_other_byte_is_the_engines() {
    let directory = scratch_dir("bridge");
    let typed = b"\x01\x00\x00\x00\x02{}";
    let received = engine(&directory, typed.len());
    let (end, output) = run(&directory, None, typed);
    assert_eq!(end, End::Ended);
    let route: Value = serde_json::from_str(ROUTE).unwrap();
    assert_eq!(route["greeting"], REMOTE_BRIDGE_GREETING);
    let greeting = format!("\n{REMOTE_BRIDGE_GREETING}\n");
    assert_eq!(output, [greeting.as_bytes(), FROM_ENGINE].concat());
    assert_eq!(received.join().unwrap(), typed);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn every_failure_comes_before_the_greeting_with_the_status_the_route_reads() {
    let directory = scratch_dir("bridge-absent");
    let route: Value = serde_json::from_str(ROUTE).unwrap();
    // The reason a client gives the status of `end`, when it comes before the greeting.
    let reason = |end: End| {
        let outcomes = route["outcomes"].as_array().unwrap();
        let read = outcomes
            .iter()
            .find(|outcome| outcome["afterGreeting"] == false && outcome["status"] == end.status());
        read.unwrap()["reason"].as_str().unwrap().to_owned()
    };
    // No start was asked for: nothing is started and nothing is written.
    assert_eq!(run(&directory, None, b""), (End::NoEngine, vec![]));
    for (started, end, named) in [
        (Started::NotRegistered, End::NotRegistered, "not_registered"),
        (Started::Refused, End::NotStarted, "not_started"),
        // Asked, and no engine ever answers.
        (Started::Asked, End::NotStarted, "not_started"),
    ] {
        let services = Fake::answering(started, None);
        assert_eq!(run(&directory, Some(&services), b""), (end, vec![]));
        assert_eq!(services.asked.load(Ordering::SeqCst), 1, "once per absence");
        assert_eq!(reason(end), named);
    }
    assert_eq!(reason(End::NoEngine), "not_started");
    assert_eq!(reason(End::Refused), "refused");
    assert_eq!(reason(End::Failed), "failed");
    // A service manager that is still at it at the bound did not start them: the bound is all of it.
    let (release, gate) = mpsc::channel();
    let slow = Arc::new(Fake {
        started: Started::Asked,
        engine: None,
        gate: Some(Mutex::new(gate)),
        asked: AtomicU32::new(0),
        answered: AtomicU32::new(0),
    });
    assert_eq!(run(&directory, Some(&slow), b""), (End::NotStarted, vec![]));
    assert_eq!(slow.answered.load(Ordering::SeqCst), 0, "it was waited for");
    release.send(()).unwrap();
    assert_eq!(End::Ended.status(), 0);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_start_brings_the_engine_up_and_another_program_holding_the_lock_is_waited_for() {
    let directory = scratch_dir("bridge-start");
    let services = Fake::answering(Started::Asked, Some(directory.clone()));
    let (end, output) = run(&directory, Some(&services), b"");
    assert_eq!(end, End::Ended);
    assert!(output.ends_with(FROM_ENGINE));
    std::fs::remove_file(directory.join(ENGINE_SOCKET)).unwrap();

    // A window on this machine holds the start lock: the bridge asks nothing and waits for it.
    let held = fs::lock_singleton(&directory, START_LOCK).unwrap();
    let waiting = Fake::answering(Started::Asked, None);
    assert_eq!(run(&directory, Some(&waiting), b"").0, End::NotStarted);
    assert_eq!(waiting.asked.load(Ordering::SeqCst), 0);
    drop(held);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_listener_that_does_not_answer_yet_is_no_engine_to_a_bridge_that_waits_for_one() {
    use std::io::{Error, ErrorKind};
    for kind in [ErrorKind::TimedOut, ErrorKind::WouldBlock] {
        let slow = Error::from(kind);
        assert!(matches!(classify(&slow, true), Ok(None)));
        assert!(matches!(classify(&slow, false), Err(End::Failed)));
    }
    for (kind, end) in [
        (ErrorKind::PermissionDenied, End::Refused),
        (ErrorKind::InvalidData, End::Refused),
    ] {
        assert_eq!(classify(&Error::from(kind), true).err(), Some(end));
    }
    for kind in [ErrorKind::NotFound, ErrorKind::ConnectionRefused] {
        assert!(matches!(classify(&Error::from(kind), false), Ok(None)));
    }
}

#[test]
fn a_socket_another_account_bound_is_refused_and_a_kernel_that_cannot_say_is_a_failure() {
    let ours = || pair().unwrap().0;
    assert!(matches!(owned_by_this_user(ours(), Ok(true)), Ok(Some(_))));
    assert_eq!(
        owned_by_this_user(ours(), Ok(false)).err(),
        Some(End::Refused)
    );
    let unknown = Err(std::io::Error::from(std::io::ErrorKind::Other));
    assert_eq!(owned_by_this_user(ours(), unknown).err(), Some(End::Failed));
}

#[test]
fn a_follower_takes_over_when_the_lock_holder_lets_go_and_asks_at_most_once() {
    let directory = scratch_dir("bridge-follower");
    let hold_briefly = || {
        let held = fs::lock_singleton(&directory, START_LOCK).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
        })
    };

    // First holder finds services unregistered and lets go: follower takes over promptly.
    let holder = hold_briefly();
    let unregistered = Fake::answering(Started::NotRegistered, None);
    let started = Instant::now();
    let bridge = Bridge {
        endpoint: &directory.join(ENGINE_SOCKET),
        directory: &directory,
        services: Some(Arc::clone(&unregistered) as Arc<dyn Services>),
        wait: Duration::from_secs(1),
    };
    let (client, input) = pair().unwrap();
    let mut output = Vec::new();
    let end = bridge.run(input, &mut output);
    drop(client);
    holder.join().unwrap();
    assert_eq!(end, End::NotRegistered);
    assert_eq!(unregistered.asked.load(Ordering::SeqCst), 1);
    assert!(started.elapsed() < Duration::from_millis(600));

    // First holder lets go without starting an engine: follower asks once and connects.
    let holder = hold_briefly();
    let starter = Fake::answering(Started::Asked, Some(directory.clone()));
    let (end, output) = run(&directory, Some(&starter), b"");
    holder.join().unwrap();
    assert_eq!(end, End::Ended);
    assert!(output.ends_with(FROM_ENGINE));
    assert_eq!(starter.asked.load(Ordering::SeqCst), 1);
    std::fs::remove_file(directory.join(ENGINE_SOCKET)).unwrap();

    // Follower that asks and never sees an engine asks at most once until deadline.
    let holder = hold_briefly();
    let silent = Fake::answering(Started::Asked, None);
    let (end, _) = run(&directory, Some(&silent), b"");
    holder.join().unwrap();
    assert_eq!(end, End::NotStarted);
    assert_eq!(silent.asked.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(directory).unwrap();
}
