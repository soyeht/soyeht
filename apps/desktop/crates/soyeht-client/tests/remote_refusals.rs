//! What this client does not do for an engine that is not on this computer (contract 22, section
//! 7), against a scripted engine on the `ssh` route, and the same commands to the local engine for
//! contrast.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{
    Command, Engine, Event, PackageOutcome, autostart::Autostart, machines::Target,
};
use soyeht_protocol::{ErrorKind, ProjectTrustChoice, client_policy, error_code, method};
use std::{
    io::{Read, Write},
    time::Duration,
};

#[path = "support/fake_engine.rs"]
mod fake_engine;
#[path = "support/fake_ssh.rs"]
mod fake_ssh;
#[path = "support/paired_engine.rs"]
mod paired_engine;
#[path = "support/mod.rs"]
mod support;
use fake_engine::{FakeEngine, listen, wait_for};
use fake_ssh::bridge;

/// A connected engine on the `ssh` route, and the scripted engine behind it.
fn remote(
    name: &str,
) -> (
    Engine,
    async_channel::Receiver<Event>,
    FakeEngine<impl Read + Write>,
    fake_ssh::Fake,
) {
    remote_on(name, None)
}

/// As [`remote`], the engine's welcome naming a machine that runs `system` when it is given.
fn remote_on(
    name: &str,
    system: Option<&str>,
) -> (
    Engine,
    async_channel::Receiver<Event>,
    FakeEngine<impl Read + Write>,
    fake_ssh::Fake,
) {
    let (ssh, pipes) = bridge(name);
    let target = Target::parse("ana@gpu-box").unwrap();
    let (engine, inbox) = Engine::start_ssh(ssh.program.clone(), target, None);
    let mut remote = FakeEngine::greeting(pipes.open(), "remote-1");
    match system {
        Some(system) => remote.handshake_on_system(system),
        None => remote.handshake(),
    }
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    (engine, inbox, remote, ssh)
}

/// Ends the engine and the scripted engine behind it, and removes what the `ssh` of the test left.
fn finish<S>(engine: Engine, remote: FakeEngine<S>, ssh: &fake_ssh::Fake) {
    drop(remote);
    engine.stop();
    std::fs::remove_dir_all(&ssh.directory).unwrap();
}

fn problem(inbox: &async_channel::Receiver<Event>) -> String {
    let Event::Problem { message, .. } =
        wait_for(inbox, |event| matches!(event, Event::Problem { .. }))
    else {
        unreachable!();
    };
    message
}

/// A request the engine reads next, after one that the client must not have sent.
fn nothing_but<S: Read + Write>(engine: &Engine, remote: &mut FakeEngine<S>) -> serde_json::Value {
    engine
        .send(Command::ClosePane {
            pane_id: "p-after".to_owned(),
        })
        .unwrap();
    remote.request()
}

#[test]
fn a_web_pane_is_asked_of_no_remote_engine_and_the_words_say_why() {
    let (engine, inbox, mut remote, ssh) = remote("web-pane");
    engine
        .send(Command::OpenWeb {
            workspace_id: "w1".to_owned(),
            url: None,
            incognito: false,
            ticket: 7,
        })
        .unwrap();
    wait_for(&inbox, |event| {
        matches!(event, Event::OpenFailed { ticket: 7 })
    });
    assert_eq!(problem(&inbox), client_policy::MACHINE_NO_WEB_PANE);
    engine
        .send(Command::NavigateWeb {
            pane_id: "p1".to_owned(),
            url: Some("https://example.com".to_owned()),
            action: None,
        })
        .unwrap();
    assert_eq!(problem(&inbox), client_policy::MACHINE_NO_WEB_PANE);
    // Neither reached the engine: the next request it reads is the one sent after them.
    let next = nothing_but(&engine, &mut remote);
    assert_eq!(next["method"], method::PANE_CLOSE, "{next}");
    finish(engine, remote, &ssh);
}

#[test]
fn the_local_engine_is_asked_for_a_web_pane() {
    let (listener, path) = listen("local-web");
    let (engine, inbox) = Engine::start_with(path.clone(), Autostart::Off);
    let mut local = FakeEngine::accept(&listener);
    local.complete(&inbox);
    engine
        .send(Command::OpenWeb {
            workspace_id: "w1".to_owned(),
            url: None,
            incognito: false,
            ticket: 7,
        })
        .unwrap();
    let asked = local.request();
    assert_eq!(asked["method"], method::PANE_CREATE, "{asked}");
    engine.stop();
}

/// The refusal a Mac's engine gives a client that is not its signed app.
fn forbidden<S: Read + Write>(remote: &mut FakeEngine<S>, request: &serde_json::Value) {
    remote.refuse(
        request,
        "forbidden_role",
        error_code(&ErrorKind::ForbiddenRole),
        "Only the signed app on this computer decides.",
    );
}

/// The choice is told in place, as the engine's own refusal is: no problem says "on a Mac this is
/// done in its own app".
fn told_in_place(inbox: &async_channel::Receiver<Event>) {
    std::thread::sleep(Duration::from_millis(300));
    while let Ok(event) = inbox.try_recv() {
        assert!(!matches!(event, Event::Problem { .. }), "{event:?}");
    }
}

fn trust() -> Command {
    Command::SetProjectTrust {
        workspace_id: "w1".to_owned(),
        trust: ProjectTrustChoice::Trusted,
    }
}

#[test]
fn what_only_the_signed_app_of_a_machine_may_do_is_said_so_when_a_remote_engine_refuses_it() {
    let (engine, inbox, mut remote, ssh) = remote_on("signed-app", Some("macos"));
    engine.send(trust()).unwrap();
    let asked = remote.request();
    assert_eq!(asked["method"], method::PROJECT_TRUST_SET, "{asked}");
    forbidden(&mut remote, &asked);
    wait_for(&inbox, |event| {
        matches!(event, Event::ProjectTrustFailed { .. })
    });
    assert_eq!(problem(&inbox), client_policy::MACHINE_SIGNED_APP_ONLY);
    finish(engine, remote, &ssh);
}

/// The engine of the machine `system` names (none when its welcome names none) refuses a decision
/// for the role: the window says nothing of a signed app, and the choice is told in place.
fn refusal_keeps_the_engines_own_words(name: &str, system: Option<&str>) {
    let (engine, inbox, mut remote, ssh) = remote_on(name, system);
    engine.send(trust()).unwrap();
    let asked = remote.request();
    forbidden(&mut remote, &asked);
    wait_for(&inbox, |event| {
        matches!(event, Event::ProjectTrustFailed { .. })
    });
    told_in_place(&inbox);
    finish(engine, remote, &ssh);
}

#[test]
fn a_linux_machine_reached_by_ssh_keeps_the_engines_own_refusal_for_the_same_decision() {
    // The signed app is a Mac's: a Linux engine that refuses for the role says why itself.
    refusal_keeps_the_engines_own_words("signed-app-linux", Some("linux"));
}

#[test]
fn an_engine_that_names_no_machine_keeps_the_engines_own_refusal_for_the_same_decision() {
    refusal_keeps_the_engines_own_words("signed-app-unnamed", None);
}

#[test]
fn a_paired_machine_keeps_the_engines_own_refusal_even_when_it_is_a_mac() {
    // Only a Mac reached by `ssh` runs as an unsigned program beside its signed app; a paired
    // machine is a device the engine knows, and what it refuses it refuses in its own words.
    let paired = paired_engine::paired_engine("mac");
    let (engine, inbox) = Engine::start_device(paired.credential, "desktop", None);
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    engine.send(trust()).unwrap();
    wait_for(&inbox, |event| {
        matches!(event, Event::ProjectTrustFailed { .. })
    });
    told_in_place(&inbox);
    engine.stop();
}

#[test]
fn the_local_engine_that_refuses_the_same_is_not_told_as_another_machines() {
    let (listener, path) = listen("local-trust");
    let (engine, inbox) = Engine::start_with(path.clone(), Autostart::Off);
    let mut local = FakeEngine::accept(&listener);
    local.complete(&inbox);
    engine.send(trust()).unwrap();
    let asked = local.request();
    forbidden(&mut local, &asked);
    wait_for(&inbox, |event| {
        matches!(event, Event::ProjectTrustFailed { .. })
    });
    told_in_place(&inbox);
    engine.stop();
}

/// A folder for the packages of a test, with one package in it. Nothing here is the profile's.
fn scratch_packages(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("soyeht-packages-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("local-face")).unwrap();
    std::fs::write(root.join("local-face").join("manifest"), b"kept").unwrap();
    root
}

/// Whether the package folder is still there after `wait`.
fn survives(root: &std::path::Path, wait: Duration) -> bool {
    let deadline = std::time::Instant::now() + wait;
    while std::time::Instant::now() < deadline {
        if !root.join("local-face").exists() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    root.join("local-face").exists()
}

#[test]
fn a_remote_engines_avatars_are_not_kept_here_and_cannot_prune_this_computers() {
    let (engine, inbox, mut remote, ssh) = remote("avatars");
    let root = scratch_packages("remote");
    engine.keep_avatar_packages_in(root.clone());
    let avatar: soyeht_protocol::Avatar = serde_json::from_value(json!({
        "avatarId": "face-1", "name": "Ana", "kind": "person", "sourceHash": "h",
        "createdAt": "2030-01-01T00:00:00Z", "updatedAt": "2030-01-01T00:00:00Z"
    }))
    .unwrap();
    engine
        .send(Command::FetchAvatarPackage(Box::new(avatar)))
        .unwrap();
    let Event::AvatarPackage(report) =
        wait_for(&inbox, |event| matches!(event, Event::AvatarPackage(_)))
    else {
        unreachable!();
    };
    assert_eq!(report.avatar_id, "face-1");
    assert_eq!(report.outcome, PackageOutcome::Failed);
    // The list of the engine's avatars decides what is kept: this engine's list keeps none of
    // this computer's, so it is not applied. The same engine cannot make this computer forget one.
    engine
        .send(Command::KeepAvatarPackages(Vec::new()))
        .unwrap();
    engine
        .send(Command::ForgetAvatarPackage("local-face".to_owned()))
        .unwrap();
    let next = nothing_but(&engine, &mut remote);
    assert_eq!(next["method"], method::PANE_CLOSE, "{next}");
    assert!(
        survives(&root, Duration::from_secs(1)),
        "the package of this computer was removed"
    );
    finish(engine, remote, &ssh);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_same_commands_from_the_local_engine_do_prune_and_forget_which_is_what_the_guard_stops() {
    // The control of the test above: the folder it watches is one these commands do remove.
    let (listener, path) = listen("local-packages");
    let (engine, inbox) = Engine::start_with(path.clone(), Autostart::Off);
    let mut local = FakeEngine::accept(&listener);
    local.complete(&inbox);
    let root = scratch_packages("local");
    engine.keep_avatar_packages_in(root.clone());
    engine
        .send(Command::KeepAvatarPackages(Vec::new()))
        .unwrap();
    assert!(!survives(&root, Duration::from_secs(10)));
    engine.stop();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_paired_machine_is_refused_a_web_pane_too() {
    let paired = paired_engine::paired_engine("mac");
    let (engine, inbox) = Engine::start_device(paired.credential, "desktop", None);
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    engine
        .send(Command::OpenWeb {
            workspace_id: "w1".to_owned(),
            url: None,
            incognito: false,
            ticket: 3,
        })
        .unwrap();
    wait_for(&inbox, |event| {
        matches!(event, Event::OpenFailed { ticket: 3 })
    });
    assert_eq!(problem(&inbox), client_policy::MACHINE_NO_WEB_PANE);
    engine.stop();
}

#[test]
fn a_role_refusal_that_is_not_the_signed_apps_keeps_the_engines_own_words() {
    let (engine, inbox, mut remote, ssh) = remote("other-role");
    // A card moved by an agent is refused for the role with the engine's words, which say more
    // than "decided in the signed app".
    engine
        .send(Command::ClosePane {
            pane_id: "p1".to_owned(),
        })
        .unwrap();
    let asked = remote.request();
    remote.refuse(
        &asked,
        "forbidden_role",
        error_code(&ErrorKind::ForbiddenRole),
        "Only a person may move task cards",
    );
    assert_eq!(problem(&inbox), "Only a person may move task cards");
    finish(engine, remote, &ssh);
}
