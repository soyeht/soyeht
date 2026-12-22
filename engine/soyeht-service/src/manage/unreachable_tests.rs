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
    assert!(manager.uninstall(&BOTH).is_err());
    assert!(manager.install(&programs(), &BOTH).is_err());
    for component in BOTH {
        assert!(layout.definition_file(component).is_file());
    }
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

#[test]
fn windows_with_a_scheduler_that_does_not_say_installs_and_removes_and_its_status_is_an_error() {
    let scratch = Scratch::new("windows-silent");
    let layout = test_layout(System::Windows, &scratch.0);
    let recorder = Recorder::answering(|call| {
        if call[0] == "powershell.exe" {
            no()
        } else {
            ok("")
        }
    });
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
