//! What this client does not do for an engine that is not on this computer (contract 22, section
//! 7), against a scripted engine on the `ssh` route, and the same commands to the local engine for
//! contrast.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use soyeht_client::{
    Command, Engine, Event, PackageFolder, PackageOutcome, autostart::Autostart, machines::Target,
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
    let (engine, inbox) =
        Engine::start_ssh(ssh.program.clone(), target, None, PackageFolder::Elsewhere);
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
    let (engine, inbox, remote, ssh) = remote("web-pane");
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
    // Neither reached the engine.
    nothing_reached_then_finish(engine, remote, &ssh);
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

/// Checks that the engine reads nothing before the request sent now, and ends both.
fn nothing_reached_then_finish<S: Read + Write>(
    engine: Engine,
    mut remote: FakeEngine<S>,
    ssh: &fake_ssh::Fake,
) {
    let next = nothing_but(&engine, &mut remote);
    assert_eq!(next["method"], method::PANE_CLOSE, "{next}");
    finish(engine, remote, ssh);
}

/// A connected engine of a paired machine, with `folder` for its avatar packages.
fn paired(folder: PackageFolder) -> (Engine, async_channel::Receiver<Event>) {
    let paired = paired_engine::paired_engine("mac");
    let (engine, inbox) = Engine::start_device(paired.credential, "desktop", None, folder);
    wait_for(&inbox, |event| matches!(event, Event::Connected(_)));
    (engine, inbox)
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
    let (engine, inbox) = paired(PackageFolder::Elsewhere);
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

#[test]
fn an_engine_that_does_not_keep_the_package_folder_is_asked_for_no_package() {
    let (engine, inbox, remote, ssh) = remote("avatars");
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
    // A removal first: were it not refused, it would remove nothing. The prune is sent only once
    // that refusal is seen, so a handle that did keep a folder would never be told to empty it.
    for command in [
        Command::ForgetAvatarPackage("no-such-face".to_owned()),
        Command::KeepAvatarPackages(Vec::new()),
    ] {
        engine.send(command).unwrap();
        wait_for(&inbox, |event| {
            matches!(event, Event::AvatarPackagesKeptElsewhere)
        });
    }
    nothing_reached_then_finish(engine, remote, &ssh);
}

#[test]
fn a_client_with_one_paired_engine_keeps_that_engines_packages_as_the_phone_does() {
    let root = scratch_packages("phone");
    let (engine, _inbox) = paired(PackageFolder::At(root.clone()));
    // The engine's list of avatars is empty, so nothing is kept.
    engine
        .send(Command::KeepAvatarPackages(Vec::new()))
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while root.join("local-face").exists() {
        assert!(std::time::Instant::now() < deadline, "not pruned");
        std::thread::sleep(Duration::from_millis(20));
    }
    engine.stop();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_paired_machine_is_refused_a_web_pane_too() {
    let (engine, inbox) = paired(PackageFolder::Elsewhere);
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

#[test]
fn a_listing_that_is_late_says_of_a_mac_that_it_may_be_asking_there() {
    for (system, words) in [
        ("macos", client_policy::FOLDER_PICKER_NO_ANSWER_MACOS),
        ("linux", client_policy::FOLDER_PICKER_NO_ANSWER),
    ] {
        let name = format!("late-{system}");
        let (engine, inbox, mut remote, ssh) = remote_on(&name, Some(system));
        engine
            .send(Command::ListFolder {
                path: None,
                name: None,
                ticket: 4,
            })
            .unwrap();
        let asked = remote.request();
        assert_eq!(asked["method"], method::FOLDER_LIST, "{asked}");
        remote.refuse(
            &asked,
            "folder_unanswered",
            error_code(&ErrorKind::FolderUnanswered),
            "The folder was not read in time",
        );
        let failed = wait_for(&inbox, |event| {
            matches!(event, Event::FolderListFailed { .. })
        });
        assert!(
            matches!(failed, Event::FolderListFailed { ticket: 4, why } if why == words),
            "{system}"
        );
        finish(engine, remote, &ssh);
    }
}
