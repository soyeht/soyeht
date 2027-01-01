//! A service manager that gives no answer: every command says so, and none reads it as a no.

use super::{
    tests::{BOTH, installed, programs},
    *,
};
use crate::{
    commands::fake::{Recorder, no, ok, state},
    layout::test_layout,
    testing::Scratch,
};

/// What `systemctl --user` prints in a shell without `XDG_RUNTIME_DIR`.
const NO_BUS: &str = "Failed to connect to user scope bus via local transport";

fn unreachable() -> CommandOutput {
    CommandOutput {
        stderr: NO_BUS.to_owned(),
        ..no()
    }
}

#[test]
fn linux_with_no_manager_to_ask_is_an_error_and_not_a_service_that_is_off() {
    let (_scratch, layout) = installed(System::Linux, "linux-no-bus", &Recorder::default(), &BOTH);
    let recorder = Recorder::answering(|_| unreachable());
    let manager = Manager::new(&layout, &recorder);
    let error = manager.status(Component::Ptyd).unwrap_err();
    assert!(matches!(error, Error::ManagerUnreachable(_)), "{error:?}");
    let said = error.to_string();
    assert!(
        said.contains("does not answer") && said.contains(NO_BUS),
        "{said}"
    );
    // The commands that change something fail too, and keep the units they could not disable.
    assert!(manager.start(&BOTH).is_err());
    assert!(manager.stop(&BOTH).is_err());
    assert!(manager.install(&programs(), &BOTH).is_err());
    for component in BOTH {
        assert!(layout.definition_file(component).is_file());
    }
    // An uninstall does not: it removes the units itself (contract 13, section 7).
    assert!(manager.uninstall(&BOTH).unwrap());
}

#[test]
fn linux_reads_the_state_a_unit_prints_as_the_answer_no() {
    let (_scratch, layout) = installed(System::Linux, "linux-off", &Recorder::default(), &BOTH);
    for (enabled, active) in [("disabled", "inactive"), ("masked", "failed")] {
        let recorder = Recorder::answering(move |call| {
            state(if call.contains(&"is-enabled") {
                enabled
            } else {
                active
            })
        });
        let status = Manager::new(&layout, &recorder)
            .status(Component::Engine)
            .unwrap();
        assert!(!status.registered && !status.running);
    }
}

/// A Task Scheduler that does what it is told, beside a PowerShell that says nothing.
fn silent_scheduler() -> Recorder {
    Recorder::answering(|call| {
        // It refuses to end a task that does not run.
        if call[0] == "powershell.exe" || call.contains(&"/End") {
            no()
        } else {
            ok("")
        }
    })
}

#[test]
fn windows_with_a_scheduler_that_does_not_say_installs_and_removes_and_its_status_is_an_error() {
    let scratch = Scratch::new("windows-silent");
    let layout = test_layout(System::Windows, &scratch.0);
    let recorder = silent_scheduler();
    let manager = Manager::new(&layout, &recorder);
    manager.install(&programs(), &[Component::Ptyd]).unwrap();
    assert!(recorder.lines().iter().any(|line| line.contains("/Run")));
    assert!(matches!(
        manager.status(Component::Ptyd),
        Err(Error::ManagerUnreachable(_))
    ));
    manager.uninstall(&[Component::Ptyd]).unwrap();
    assert!(recorder.lines().iter().any(|line| line.contains("/Delete")));
}

#[test]
fn windows_starts_and_stops_a_task_nobody_says_is_running_or_not() {
    let (_scratch, layout) = installed(System::Windows, "windows-act", &silent_scheduler(), &BOTH);
    let recorder = silent_scheduler();
    let manager = Manager::new(&layout, &recorder);
    let ran = |what: &str| {
        let lines = recorder.lines();
        lines.iter().filter(|line| line.contains(what)).count()
    };
    manager.start(&BOTH).unwrap();
    assert_eq!(ran("/Run"), 2);
    manager.stop(&BOTH).unwrap();
    assert_eq!(ran("/End"), 2);

    // A program that is still there was not stopped, and one that runs is not started again.
    let _held = soyeht_platform::fs::lock_singleton(&layout.data, Component::Ptyd.lock()).unwrap();
    assert!(matches!(
        manager.stop(&[Component::Ptyd]),
        Err(Error::ManagerUnreachable(_))
    ));
    manager.start(&[Component::Ptyd]).unwrap();
    assert_eq!(ran("/Run"), 2);
}

#[test]
fn linux_install_removes_new_unit_file_when_first_systemctl_call_fails() {
    let scratch = Scratch::new("linux-fresh-no-bus");
    let layout = test_layout(System::Linux, &scratch.0);
    let recorder = Recorder::answering(|_| unreachable());
    assert!(
        Manager::new(&layout, &recorder)
            .install(&programs(), &[Component::Ptyd])
            .is_err()
    );
    assert!(!layout.definition_file(Component::Ptyd).exists());
}

#[test]
fn linux_stop_stops_an_active_unit_even_after_its_unit_file_was_removed() {
    let scratch = Scratch::new("linux-stop-orphan");
    let layout = test_layout(System::Linux, &scratch.0);
    let engine = layout.profile.engine_systemd_unit;
    let ptyd = layout.profile.ptyd_systemd_unit;
    let active = Recorder::answering(move |call| {
        if call.contains(&"is-active") && call.contains(&engine) {
            ok("active")
        } else if call.contains(&"is-active") {
            state("inactive")
        } else {
            ok("")
        }
    });
    Manager::new(&layout, &active).stop(&BOTH).unwrap();
    let lines = active.lines();
    assert!(
        lines.contains(&format!("systemctl --user stop {engine}")),
        "{lines:?}"
    );
    assert!(
        !lines.contains(&format!("systemctl --user stop {ptyd}")),
        "{lines:?}"
    );
}
