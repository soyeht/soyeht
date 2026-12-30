//! `service start` and a program that runs without its service (contract 13, section 3).

use super::{
    tests::{BOTH, installed, launchd, mentions, programs, task_scheduler},
    uninstall_tests::{ending_engine_first, running_programs},
    *,
};
use crate::{
    commands::fake::{Recorder, no, ok, state},
    layout::test_layout,
    testing::Scratch,
};

/// A service manager that has the units or agents registered and none of them running.
fn idle_services(system: System) -> Recorder {
    match system {
        System::Linux => Recorder::answering(|arguments| {
            if arguments.contains(&"is-active") {
                state("inactive")
            } else {
                ok("")
            }
        }),
        System::Macos => launchd(true, false),
        System::Windows => task_scheduler("stopped\r\n"),
    }
}

/// Both services of `system` registered and none of them running.
fn both_idle(system: System, label: &str) -> (Scratch, Layout) {
    let label = format!("{label}-{}", system.name());
    installed(system, &label, &idle_services(system), &BOTH)
}

#[test]
fn start_leaves_alone_a_component_whose_program_runs_though_the_service_manager_says_idle() {
    // The window started the supervisor itself, and then the person registered the units: the
    // unit is idle but the program holds the lock.
    for (system, label) in [
        (System::Linux, "linux-start-held"),
        (System::Macos, "mac-start-held"),
    ] {
        let (_scratch, layout) =
            installed(system, label, &idle_services(system), &[Component::Ptyd]);
        let started =
            |recorder: &Recorder| mentions(recorder, " start ") || mentions(recorder, "bootstrap");
        let lock =
            soyeht_platform::fs::lock_singleton(&layout.data, Component::Ptyd.lock()).unwrap();
        let held = idle_services(system);
        Manager::new(&layout, &held)
            .start(&[Component::Ptyd])
            .unwrap();
        assert!(!started(&held), "{system:?}: {:?}", held.lines());
        // With nothing holding the lock the same call starts it.
        drop(lock);
        let free = idle_services(system);
        Manager::new(&layout, &free)
            .start(&[Component::Ptyd])
            .unwrap();
        assert!(started(&free), "{system:?}: {:?}", free.lines());
    }
}

#[test]
fn an_engine_only_start_on_linux_starts_the_supervisor_first_when_it_is_registered_and_free() {
    let system = System::Linux;
    let (_scratch, layout) = installed(system, "linux-engine-only", &idle_services(system), &BOTH);
    let starts = |recorder: &Recorder| -> Vec<String> {
        recorder
            .lines()
            .into_iter()
            .filter(|line| line.contains(" start "))
            .collect()
    };
    let free = idle_services(system);
    Manager::new(&layout, &free)
        .start(&[Component::Engine])
        .unwrap();
    let (ptyd, engine) = (
        layout.profile.ptyd_systemd_unit,
        layout.profile.engine_systemd_unit,
    );
    assert_eq!(
        starts(&free),
        [
            format!("systemctl --user start {ptyd}"),
            format!("systemctl --user start {engine}")
        ]
    );
    // The window's supervisor holds its lock: the unit is not started beside it.
    let lock = soyeht_platform::fs::lock_singleton(&layout.data, Component::Ptyd.lock()).unwrap();
    let held = idle_services(system);
    Manager::new(&layout, &held)
        .start(&[Component::Engine])
        .unwrap();
    assert_eq!(starts(&held), [format!("systemctl --user start {engine}")]);
    drop(lock);
}

#[test]
fn an_engine_only_start_on_linux_asks_for_no_supervisor_that_is_not_registered() {
    let scratch = Scratch::new("linux-no-supervisor");
    let layout = test_layout(System::Linux, &scratch.0);
    // Only the engine is registered: the supervisor has no unit file.
    let idle = idle_services(System::Linux);
    Manager::new(&layout, &idle)
        .install(&programs(), &[Component::Engine])
        .unwrap();
    let recorder = idle_services(System::Linux);
    Manager::new(&layout, &recorder)
        .start(&[Component::Engine])
        .unwrap();
    let ptyd = layout.profile.ptyd_systemd_unit;
    assert!(
        !mentions(&recorder, &format!("start {ptyd}")),
        "{:?}",
        recorder.lines()
    );
    assert!(
        mentions(&recorder, " start "),
        "the engine itself is started"
    );
}

#[test]
fn start_fails_not_registered_even_when_lock_is_held_or_linux_unit_is_disabled() {
    for system in [System::Macos, System::Linux, System::Windows] {
        let scratch = Scratch::new(&format!("unreg-held-{}", system.name()));
        let layout = test_layout(system, &scratch.0);
        let _lock =
            soyeht_platform::fs::lock_singleton(&layout.data, Component::Engine.lock()).unwrap();
        let recorder = Recorder::answering(|_| no());
        let error = Manager::new(&layout, &recorder)
            .start(&[Component::Engine])
            .unwrap_err();
        assert!(matches!(error, Error::NotRegistered), "{system:?}: {error}");
    }
    let (_scratch, layout) = installed(
        System::Linux,
        "linux-disabled-start",
        &Recorder::default(),
        &[Component::Engine],
    );
    let disabled = Recorder::answering(|call| {
        if call.contains(&"is-enabled") {
            state("disabled")
        } else {
            state("inactive")
        }
    });
    let error = Manager::new(&layout, &disabled)
        .start(&[Component::Engine])
        .unwrap_err();
    assert!(matches!(error, Error::NotRegistered), "{error}");
    assert!(!mentions(&disabled, " start "), "{:?}", disabled.lines());
}

#[test]
fn install_of_engine_alone_on_linux_starts_supervisor_before_engine_and_leaves_running_alone() {
    let (_scratch, layout) = installed(
        System::Linux,
        "linux-install-engine-only",
        &idle_services(System::Linux),
        &[Component::Ptyd],
    );
    let (ptyd, engine) = (
        layout.profile.ptyd_systemd_unit,
        layout.profile.engine_systemd_unit,
    );
    let free = idle_services(System::Linux);
    Manager::new(&layout, &free)
        .install(&programs(), &[Component::Engine])
        .unwrap();
    let lines = free.lines();
    let ptyd_start = lines
        .iter()
        .position(|line| line == &format!("systemctl --user start {ptyd}"))
        .unwrap();
    let engine_enable = lines
        .iter()
        .position(|line| line == &format!("systemctl --user enable --now {engine}"))
        .unwrap();
    assert!(ptyd_start < engine_enable, "{lines:?}");

    let _lock = soyeht_platform::fs::lock_singleton(&layout.data, Component::Ptyd.lock()).unwrap();
    let held = idle_services(System::Linux);
    Manager::new(&layout, &held)
        .install(&programs(), &[Component::Engine])
        .unwrap();
    assert!(
        !mentions(&held, &format!("start {ptyd}")),
        "{:?}",
        held.lines()
    );
}

#[test]
fn macos_start_reloads_a_stopped_loaded_agent_and_leaves_a_running_one_alone() {
    let (_scratch, layout) = installed(
        System::Macos,
        "mac-start-reload",
        &launchd(true, false),
        &[Component::Engine],
    );
    let stopped = launchd(true, true);
    Manager::new(&layout, &stopped)
        .start(&[Component::Engine])
        .unwrap();
    let lines = stopped.lines();
    let out = lines.iter().position(|l| l.contains("bootout")).unwrap();
    let load = lines.iter().position(|l| l.contains("bootstrap")).unwrap();
    assert!(out < load && !mentions(&stopped, "kickstart"), "{lines:?}");

    let running = Recorder::answering(|_| ok("state = running\n"));
    Manager::new(&layout, &running)
        .start(&[Component::Engine])
        .unwrap();
    assert!(!mentions(&running, "bootout") && !mentions(&running, "bootstrap"));
}

#[test]
fn macos_service_status_sees_an_agent_running_in_the_user_domain() {
    let (_scratch, layout) = installed(
        System::Macos,
        "mac-status-user",
        &launchd(true, false),
        &[Component::Engine],
    );
    let engine = layout.profile.engine_launchd_label;
    let user_target = format!("user/501/{engine}");
    let recorder = Recorder::answering(move |call| match call {
        ["launchctl", "print", target] if *target == user_target => ok("state = running\n"),
        ["launchctl", "print", _] => no(),
        _ => ok(""),
    });
    let status = Manager::new(&layout, &recorder)
        .status(Component::Engine)
        .unwrap();
    assert!(status.registered && status.running);
}

#[test]
fn status_reports_running_for_a_detached_program_on_every_system() {
    for system in [System::Macos, System::Linux, System::Windows] {
        let (_scratch, layout) = both_idle(system, "status-detached");
        let _lock =
            soyeht_platform::fs::lock_singleton(&layout.data, Component::Engine.lock()).unwrap();
        for (component, running) in [(Component::Engine, true), (Component::Ptyd, false)] {
            let status = Manager::new(&layout, &idle_services(system))
                .status(component)
                .unwrap();
            assert!(status.registered, "{system:?}: {status:?}");
            assert_eq!(status.running, running, "{system:?}: {status:?}");
        }
    }
}

#[test]
fn stop_ends_detached_programs_engine_first_and_only_for_asked_components() {
    for system in [System::Macos, System::Linux, System::Windows] {
        let (_scratch, layout) = both_idle(system, "stop-detached");
        for (asked, left) in [(&BOTH[..], 0), (&[Component::Engine][..], 1)] {
            let held = running_programs(&layout);
            let manager = ending_engine_first(idle_services(system), &layout, &held, || {});
            Manager::new(&layout, &manager).stop(asked).unwrap();
            assert_eq!(manager.terminated.borrow().len(), asked.len(), "{system:?}");
            assert_eq!(held.borrow().len(), left, "{system:?}");
            assert!(held.borrow().iter().all(|(c, _)| *c == Component::Ptyd));
        }
        for component in BOTH {
            assert!(layout.definition_file(component).is_file(), "{system:?}");
        }
    }
}
