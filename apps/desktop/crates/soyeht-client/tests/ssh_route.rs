//! The client's `ssh` route against a program that stands for `ssh` (contract 22, section 4).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{
    Engine, Event, PackageFolder,
    machines::{Reason, Target},
};
use soyeht_platform::testing::load_scaled;
use soyeht_protocol::method;
use std::time::{Duration, Instant};

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
use fake_engine::{FakeEngine, next, wait_for};
use fake_ssh::{bridge, counting};

fn target() -> Target {
    Target::parse("ana@gpu-box").unwrap()
}

/// An engine handle on the `ssh` route that runs the program of `ssh`.
fn start(ssh: &fake_ssh::Fake) -> (Engine, async_channel::Receiver<Event>) {
    let folder = PackageFolder::Elsewhere;
    Engine::start_ssh(ssh.program.clone(), target(), None, folder)
}

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + load_scaled(Duration::from_secs(10));
    while !ready() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_engine_on_the_ssh_route_is_spoken_to_but_given_no_web_host_and_its_web_commands_are_refused()
{
    let (ssh, pipes) = bridge("web");
    let (engine, inbox) = start(&ssh);
    let mut remote = FakeEngine::greeting(pipes.open(), "remote-1");
    let hello = remote.handshake_hello();
    // The window's browser is offered to the engine of this computer only.
    assert!(hello["params"]["capabilities"].is_null(), "{hello}");
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));

    remote.send(
        &json!({"jsonrpc": "2.0", "id": "w1", "method": method::WEB_COMMAND,
        "params": {"paneId": "web1", "command": "screenshot", "args": {}, "timeoutMs": 1000,
            "operationKey": "op1"}}),
    );
    let refusal = remote.request();
    assert_eq!(refusal["id"], "w1");
    assert!(refusal["error"]["message"].is_string(), "{refusal}");
    assert!(refusal["result"].is_null());

    // The pipe the program's helper holds open ends with the engine of the test.
    drop(remote);
    engine.stop();
    assert_eq!(route_end(&inbox), Reason::Ended);
    std::fs::remove_dir_all(&ssh.directory).unwrap();
}

/// The reason of the next end of the route.
fn route_end(inbox: &async_channel::Receiver<Event>) -> Reason {
    let Event::RouteEnded(end) = wait_for(inbox, |event| matches!(event, Event::RouteEnded(_)))
    else {
        unreachable!();
    };
    end.reason
}

#[test]
fn a_route_that_needs_the_person_is_dialled_again_only_when_they_ask() {
    let ssh = counting(
        "person",
        "echo 'ana@gpu-box: Permission denied (publickey).' >&2; exit 255",
    );
    let (engine, inbox) = start(&ssh);
    assert_eq!(route_end(&inbox), Reason::NeedsLogin);
    assert!(matches!(next(&inbox), Event::Disconnected(_)));
    // The first wait of a timer is a second: nothing dials in twice that.
    std::thread::sleep(Duration::from_millis(2200));
    assert_eq!(
        ssh.starts(),
        1,
        "a timer dialled a route that needs the person"
    );

    // The system waking is not the person: the route stays as it is.
    engine.wake();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(
        ssh.starts(),
        1,
        "a wake dialled a route that needs the person"
    );

    engine.try_again();
    wait_until("the route was not dialled again", || ssh.starts() == 2);
    engine.stop();
    std::fs::remove_dir_all(&ssh.directory).unwrap();
}

#[test]
fn a_route_that_could_not_be_reached_is_dialled_again_by_the_timer() {
    let ssh = counting(
        "lost",
        "echo 'ssh: connect to host gpu-box port 22: Connection refused' >&2; exit 255",
    );
    let (engine, inbox) = start(&ssh);
    assert_eq!(route_end(&inbox), Reason::Unreachable);
    wait_until("the timer did not dial again", || ssh.starts() >= 2);
    engine.stop();
    std::fs::remove_dir_all(&ssh.directory).unwrap();
}

#[test]
fn stopping_the_engine_ends_an_ssh_that_is_still_dialling() {
    // An `ssh` that never answers, and says who it is.
    let ssh = counting(
        "dialling",
        "echo $$ > \"$(dirname \"$0\")/pid\"; exec sleep 60",
    );
    let (engine, _inbox) = start(&ssh);
    let pid_file = ssh.directory.join("pid");
    wait_until("ssh was not started", || {
        std::fs::read_to_string(&pid_file).is_ok_and(|pid| !pid.trim().is_empty())
    });
    let pid = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .to_owned();
    let running = || {
        std::process::Command::new("kill")
            .args(["-0", &pid])
            .status()
            .unwrap()
            .success()
    };
    assert!(running());
    engine.stop();
    wait_until("the ssh of a stopped engine went on dialling", || {
        !running()
    });
    std::fs::remove_dir_all(&ssh.directory).unwrap();
}
