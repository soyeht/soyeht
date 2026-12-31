//! What an uninstall does to a program that still runs after its registration is gone
//! (contract 13, section 7, ADR 0131).

use super::{
    tests::{BOTH, installed, programs, task_scheduler},
    *,
};
use crate::{
    commands::fake::{Recorder, no, ok},
    layout::test_layout,
    testing::Scratch,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The locks the programs of both components hold while they run, as they hold them.
pub(super) type Held = Rc<RefCell<Vec<(Component, std::fs::File)>>>;

pub(super) fn running_programs(layout: &Layout) -> Held {
    let held = Held::default();
    for component in [Component::Ptyd, Component::Engine] {
        let lock = soyeht_platform::fs::lock_singleton(&layout.data, component.lock()).unwrap();
        held.borrow_mut().push((component, lock));
    }
    held
}

/// `manager` under which a program that is asked to end lets go of its lock: the engine is asked
/// first, and is gone before the supervisor is asked. `check` runs before each of them ends.
pub(super) fn ending_engine_first(
    manager: Recorder,
    layout: &Layout,
    held: &Held,
    check: impl Fn() + 'static,
) -> Recorder {
    let (held, asked, data) = (held.clone(), Cell::new(0), layout.data.clone());
    manager.ending_programs_with(move |_| {
        check();
        asked.set(asked.get() + 1);
        let ended = if asked.get() == 1 {
            Component::Engine
        } else {
            assert!(!soyeht_platform::fs::singleton_held(&data, Component::Engine.lock()).unwrap());
            Component::Ptyd
        };
        held.borrow_mut()
            .retain(|(component, _)| *component != ended);
    })
}

/// An uninstall after which a program still runs, which it says.
fn left_running(layout: &Layout, recorder: &Recorder) {
    let error = Manager::new(layout, recorder).uninstall(&BOTH).unwrap_err();
    assert!(matches!(error, Error::StillRunning), "{error}");
}

/// A manager that answers no to everything, so that only the programs' end can be asked for, which
/// works: what `held` holds is let go.
fn unreachable(held: &Held) -> Recorder {
    let held = held.clone();
    Recorder::answering(|_| no()).ending_programs_with(move |_| held.borrow_mut().clear())
}

/// Both units installed on Linux and both programs running.
fn installed_and_running(name: &str) -> (Scratch, Layout, Held) {
    let (scratch, layout) = installed(System::Linux, name, &Recorder::default(), &BOTH);
    let held = running_programs(&layout);
    (scratch, layout, held)
}

/// A systemd manager that refuses to disable the engine's unit and does everything else.
fn engine_stays_enabled(layout: &Layout) -> Recorder {
    let engine = layout.profile.engine_systemd_unit;
    Recorder::answering(move |line| {
        if line.join(" ").contains(&format!("disable --now {engine}")) {
            no()
        } else {
            ok("")
        }
    })
}

#[test]
fn uninstall_ends_the_programs_the_window_started_engine_first() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-running",
        &Recorder::default(),
        &BOTH,
    );
    let held = running_programs(&layout);
    let data = layout.data.clone();
    let recorder = ending_engine_first(Recorder::default(), &layout, &held, move || {
        // The record is written before any program is asked to end.
        let record = soyeht_platform::fs::uninstall_record(&data).unwrap();
        assert!(record.is_some());
    });
    Manager::new(&layout, &recorder).uninstall(&BOTH).unwrap();
    assert_eq!(*recorder.terminated.borrow(), [std::process::id(); 2]);
    assert!(held.borrow().is_empty());
    assert!(!layout.definition_file(Component::Engine).exists());
}

#[test]
fn uninstall_asks_nobody_when_no_program_runs() {
    let (_scratch, layout) =
        installed(System::Linux, "uninstall-idle", &Recorder::default(), &BOTH);
    let recorder = Recorder::default();
    Manager::new(&layout, &recorder).uninstall(&BOTH).unwrap();
    assert!(recorder.terminated.borrow().is_empty());
}

#[test]
fn uninstall_says_so_when_a_program_does_not_end_and_still_asks_the_other() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-stuck",
        &Recorder::default(),
        &BOTH,
    );
    let held = running_programs(&layout);
    // Nothing lets go of its lock.
    let recorder = Recorder::default().ending_programs_with(|_| {});
    left_running(&layout, &recorder);
    assert_eq!(recorder.terminated.borrow().len(), 2);
    // The services are unregistered all the same.
    assert!(!layout.definition_file(Component::Ptyd).exists());
    // It waited for the bound, in short steps, for each program.
    assert_eq!(
        recorder.pauses.borrow().len(),
        2 * (END_WAIT.as_millis() / END_POLL.as_millis()) as usize
    );
    drop(held);
}

#[test]
fn uninstall_unregisters_the_other_service_when_one_program_cannot_be_asked() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-refused",
        &Recorder::default(),
        &BOTH,
    );
    let held = running_programs(&layout);
    // The engine's process is another account's: the system refuses. The supervisor is asked
    // all the same and ends.
    let recorder = Recorder::default()
        .refusing_the_first_end(io::ErrorKind::PermissionDenied)
        .ending_programs_with({
            let held = held.clone();
            move |_| {
                held.borrow_mut()
                    .retain(|(component, _)| *component != Component::Ptyd)
            }
        });
    let error = Manager::new(&layout, &recorder)
        .uninstall(&BOTH)
        .unwrap_err();
    assert!(
        matches!(&error, Error::Io(inner) if inner.kind() == io::ErrorKind::PermissionDenied),
        "{error}"
    );
    assert_eq!(recorder.terminated.borrow().len(), 2);
    assert!(!layout.definition_file(Component::Engine).exists());
    assert!(!layout.definition_file(Component::Ptyd).exists());
    drop(held);
}

#[test]
fn uninstall_leaves_a_record_that_install_takes_away() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-record",
        &Recorder::default(),
        &BOTH,
    );
    let record = || soyeht_platform::fs::uninstall_record(&layout.data).unwrap();
    assert_eq!(record(), None);
    Manager::new(&layout, &Recorder::default())
        .uninstall(&BOTH)
        .unwrap();
    let first = record().unwrap();
    // Another uninstall leaves another value, which is how an open window tells them apart.
    Manager::new(&layout, &Recorder::default())
        .install(&programs(), &BOTH)
        .unwrap();
    assert_eq!(record(), None);
    Manager::new(&layout, &Recorder::default())
        .uninstall(&[Component::Engine])
        .unwrap();
    // One component is enough: the window must not start the engine again.
    assert_ne!(record().unwrap(), first);
}

#[test]
fn uninstall_unregisters_the_other_service_when_one_registration_cannot_be_removed() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-unregister",
        &Recorder::default(),
        &BOTH,
    );
    let recorder = engine_stays_enabled(&layout);
    let error = Manager::new(&layout, &recorder)
        .uninstall(&BOTH)
        .unwrap_err();
    assert!(matches!(error, Error::Failed { .. }), "{error}");
    let ptyd = layout.profile.ptyd_systemd_unit;
    assert!(
        recorder
            .lines()
            .contains(&format!("systemctl --user disable --now {ptyd}"))
    );
    assert!(!layout.definition_file(Component::Ptyd).exists());
}

#[test]
fn uninstall_does_not_ask_a_program_that_ended_between_the_lock_and_the_request() {
    let (_scratch, layout) =
        installed(System::Linux, "uninstall-gone", &Recorder::default(), &BOTH);
    let held = running_programs(&layout);
    struct Gone(Held);
    impl Commands for Gone {
        fn run(&self, _: &str, _: &[&str]) -> Result<CommandOutput> {
            Ok(ok(""))
        }
        fn terminate(&self, _: u32) -> io::Result<()> {
            self.0.borrow_mut().clear();
            Err(io::ErrorKind::NotFound.into())
        }
    }
    Manager::new(&layout, &Gone(held.clone()))
        .uninstall(&BOTH)
        .unwrap();
    assert!(held.borrow().is_empty());
}

/// What the wake lock changed in the system is put back when the service manager ends the engine,
/// which does not let go of it (Task Scheduler ends the process).
#[test]
fn stop_puts_the_power_settings_back_once_the_engine_is_gone() {
    let (_scratch, layout) = installed(
        System::Windows,
        "stop-power",
        &task_scheduler("running"),
        &BOTH,
    );
    // The engine has run here: its lock file is there, and free.
    drop(soyeht_platform::fs::lock_singleton(&layout.data, Component::Engine.lock()).unwrap());
    let recorder = task_scheduler("running");
    Manager::new(&layout, &recorder).stop(&BOTH).unwrap();
    assert_eq!(
        *recorder.power_put_back.borrow(),
        std::slice::from_ref(&layout.data)
    );
    assert_eq!(
        *recorder.power_locked.borrow(),
        [true],
        "the engine's lock is held while the settings are put back"
    );
    assert!(
        !soyeht_platform::fs::singleton_held(&layout.data, Component::Engine.lock()).unwrap(),
        "and let go after"
    );

    // The supervisor alone has nothing to put back.
    let recorder = task_scheduler("running");
    Manager::new(&layout, &recorder)
        .stop(&[Component::Ptyd])
        .unwrap();
    assert!(recorder.power_put_back.borrow().is_empty());

    // An engine that still holds its lock would not know its change was undone.
    let held = running_programs(&layout);
    let recorder = task_scheduler("running");
    let error = Manager::new(&layout, &recorder).stop(&BOTH).unwrap_err();
    assert!(matches!(error, Error::StillRunning), "{error}");
    assert!(recorder.power_put_back.borrow().is_empty());
    drop(held);
}

#[test]
fn stop_puts_the_power_settings_back_even_when_stopping_ptyd_fails() {
    let (_scratch, layout) = installed(
        System::Windows,
        "stop-power-ptyd-fail",
        &task_scheduler("running"),
        &BOTH,
    );
    drop(soyeht_platform::fs::lock_singleton(&layout.data, Component::Engine.lock()).unwrap());
    let ptyd = layout.profile.ptyd_windows_task;
    let recorder = Recorder::answering(move |call| match call {
        ["powershell.exe", ..] => ok("running"),
        ["schtasks", "/End", "/TN", name] if *name == ptyd => no(),
        _ => ok(""),
    });
    let error = Manager::new(&layout, &recorder).stop(&BOTH).unwrap_err();
    assert!(matches!(error, Error::Failed { .. }), "{error}");
    assert_eq!(
        *recorder.power_put_back.borrow(),
        std::slice::from_ref(&layout.data)
    );
}

#[test]
fn uninstall_puts_the_power_settings_back_after_the_engine_is_ended() {
    let (_scratch, layout) = installed(
        System::Windows,
        "uninstall-power",
        &task_scheduler("running"),
        &BOTH,
    );
    let held = running_programs(&layout);
    let data = layout.data.clone();
    let recorder = task_scheduler("stopped").ending_programs_with({
        let held = held.clone();
        move |_| held.borrow_mut().clear()
    });
    Manager::new(&layout, &recorder).uninstall(&BOTH).unwrap();
    assert_eq!(*recorder.power_put_back.borrow(), [data]);
    assert!(held.borrow().is_empty());

    // An engine that cannot be ended is not undone under: the uninstall says so.
    let (_scratch, layout) = installed(
        System::Windows,
        "uninstall-power-stuck",
        &task_scheduler("running"),
        &BOTH,
    );
    let held = running_programs(&layout);
    let recorder = task_scheduler("stopped").ending_programs_with(|_| {});
    assert!(Manager::new(&layout, &recorder).uninstall(&BOTH).is_err());
    assert!(recorder.power_put_back.borrow().is_empty());
    drop(held);
}

/// Where `systemctl enable` links the engine's unit, with its folder made.
fn wants_link(layout: &Layout) -> std::path::PathBuf {
    let wants = layout
        .definition_file(Component::Engine)
        .with_file_name("default.target.wants");
    std::fs::create_dir_all(&wants).unwrap();
    wants.join(layout.name(Component::Engine))
}

/// A manager that does not answer and starts the engine again once it was ended.
fn restarting(layout: &Layout, held: &Held) -> Recorder {
    Recorder::answering(|_| no()).ending_programs_with({
        let (held, data) = (held.clone(), layout.data.clone());
        move |_| {
            let mut held = held.borrow_mut();
            let engine_runs = held.iter().any(|(c, _)| *c == Component::Engine);
            if engine_runs {
                held.retain(|(c, _)| *c != Component::Engine);
            } else {
                // The supervisor is asked last, and by then the engine is back.
                held.clear();
                let lock = Component::Engine.lock();
                let lock = soyeht_platform::fs::lock_singleton(&data, lock).unwrap();
                held.push((Component::Engine, lock));
            }
        }
    })
}

/// From a shell with no user bus `systemctl --user` fails, which stops no uninstall: the units'
/// files and links are removed here.
#[test]
fn uninstall_removes_the_units_itself_when_the_service_manager_cannot_be_asked() {
    let (_scratch, layout, held) = installed_and_running("uninstall-unreachable");
    // The link `systemctl enable` makes, which a plain file stands in for.
    let link = wants_link(&layout);
    std::fs::write(&link, "").unwrap();
    let recorder = unreachable(&held);
    let manager = Manager::new(&layout, &recorder);
    assert!(
        manager.require_manager(&BOTH).is_err(),
        "for a run inside Soyeht"
    );
    assert!(manager.uninstall(&BOTH).unwrap(), "removed unseen");
    let probe = "systemctl --user show-environment";
    assert_eq!(
        recorder.lines(),
        [probe, probe],
        "nobody was asked to do anything"
    );
    assert_eq!(recorder.terminated.borrow().len(), 1);
    assert!(!link.exists());
    for component in BOTH {
        assert!(!layout.definition_file(component).exists());
    }
}

/// A login with no user manager, and programs a window started: there is nothing to ask, and
/// any program ended under an unseen manager is watched for a restart; when nothing runs, no
/// wait is added.
#[test]
fn with_no_units_and_no_service_manager_the_programs_are_ended_and_that_is_all() {
    let scratch = Scratch::new("uninstall-no-manager");
    let layout = test_layout(System::Linux, &scratch.0);
    ensure_private_dir(&layout.data).unwrap();
    let held = running_programs(&layout);
    let recorder = unreachable(&held);
    let manager = Manager::new(&layout, &recorder);
    assert!(!manager.uninstall(&BOTH).unwrap());
    assert_eq!(recorder.lines(), ["systemctl --user show-environment"]);
    assert_eq!(recorder.terminated.borrow().len(), 1);
    assert_eq!(*recorder.pauses.borrow(), [RESTART_WAIT]);

    // Nothing running now: no wait is added.
    let idle = Recorder::answering(|_| no());
    assert!(!Manager::new(&layout, &idle).uninstall(&BOTH).unwrap());
    assert!(idle.pauses.borrow().is_empty());
}

/// A second uninstall after the unit files were deleted still watches any running program it
/// ended under an unseen systemd, and reports it when systemd brings it back.
#[test]
fn a_repeated_uninstall_under_unseen_systemd_still_reports_restarted_programs() {
    let scratch = Scratch::new("uninstall-unseen-repeat");
    let layout = test_layout(System::Linux, &scratch.0);
    ensure_private_dir(&layout.data).unwrap();
    let held = running_programs(&layout);
    let recorder = restarting(&layout, &held);
    left_running(&layout, &recorder);
    assert_eq!(*recorder.pauses.borrow(), [RESTART_WAIT]);
}

/// A dangling link in `default.target.wants` goes even when its unit file is already missing.
#[test]
fn systemd_uninstall_removes_dangling_wants_link_when_unit_file_is_missing() {
    let scratch = Scratch::new("uninstall-dangling-link");
    let layout = test_layout(System::Linux, &scratch.0);
    let link = wants_link(&layout);
    #[cfg(unix)]
    std::os::unix::fs::symlink(layout.definition_file(Component::Engine), &link).unwrap();
    #[cfg(not(unix))]
    std::fs::write(&link, "").unwrap();
    assert!(!layout.definition_file(Component::Engine).exists());
    Manager::new(&layout, &Recorder::default())
        .uninstall(&[Component::Engine])
        .unwrap();
    assert!(std::fs::symlink_metadata(&link).is_err());
}

/// A manager that runs and could not be told starts an ended program again.
#[test]
fn a_program_an_unreached_manager_starts_again_is_reported() {
    let (_scratch, layout, held) = installed_and_running("uninstall-restarted");
    let recorder = restarting(&layout, &held);
    left_running(&layout, &recorder);
    assert_eq!(*recorder.pauses.borrow(), [RESTART_WAIT]);
}

/// A unit that could not be disabled starts its program again: no record stays for it to run
/// under, which an open window would read as "do not start it".
#[test]
fn an_uninstall_that_failed_leaves_no_record() {
    let (_scratch, layout) = installed(
        System::Linux,
        "uninstall-failed-record",
        &Recorder::default(),
        &BOTH,
    );
    let recorder = engine_stays_enabled(&layout);
    assert!(Manager::new(&layout, &recorder).uninstall(&BOTH).is_err());
    assert_eq!(
        soyeht_platform::fs::uninstall_record(&layout.data).unwrap(),
        None
    );
}

#[test]
fn macos_stop_and_uninstall_remove_jobs_from_both_gui_and_user_domains() {
    let (_scratch, layout) = installed(
        System::Macos,
        "mac-both-domains",
        &tests::launchd(true, false),
        &BOTH,
    );
    let engine = layout.profile.engine_launchd_label;
    let ptyd = layout.profile.ptyd_launchd_label;
    // Installed over SSH in `user/501`, stopped and uninstalled from a desktop with `gui/501`.
    let loaded_in = |targets: Vec<String>| {
        Recorder::answering(move |call| match call {
            ["launchctl", "print", target] if targets.iter().any(|t| t == target) => {
                ok("state = running\n")
            }
            ["launchctl", "print", _] => no(),
            _ => ok(""),
        })
    };
    let stop_targets = vec![
        format!("user/501/{engine}"),
        format!("gui/501/{ptyd}"),
        format!("user/501/{ptyd}"),
    ];
    let stop_rec = loaded_in(stop_targets);
    Manager::new(&layout, &stop_rec).stop(&BOTH).unwrap();
    let bootouts = |rec: &Recorder| -> Vec<String> {
        rec.lines()
            .into_iter()
            .filter(|line| line.contains("bootout"))
            .collect()
    };
    assert_eq!(
        bootouts(&stop_rec),
        [
            format!("launchctl bootout user/501/{engine}"),
            format!("launchctl bootout gui/501/{ptyd}"),
            format!("launchctl bootout user/501/{ptyd}"),
        ]
    );
    let uninstall_rec = loaded_in(vec![
        format!("user/501/{engine}"),
        format!("user/501/{ptyd}"),
    ]);
    Manager::new(&layout, &uninstall_rec)
        .uninstall(&BOTH)
        .unwrap();
    assert_eq!(
        bootouts(&uninstall_rec),
        [
            format!("launchctl bootout user/501/{engine}"),
            format!("launchctl bootout user/501/{ptyd}"),
        ]
    );
}

#[test]
fn windows_service_stop_waits_for_the_engine_before_putting_power_back() {
    let (_scratch, layout) = installed(
        System::Windows,
        "stop-power-wait",
        &task_scheduler("running"),
        &[Component::Engine],
    );
    let held = running_programs(&layout);
    struct DelayedEnd {
        held: Held,
        pauses: Cell<usize>,
        power: Cell<bool>,
    }
    impl Commands for DelayedEnd {
        fn run(&self, program: &str, _: &[&str]) -> Result<CommandOutput> {
            Ok(ok(if program == "powershell.exe" {
                "running"
            } else {
                ""
            }))
        }
        fn pause(&self, _: Duration) {
            let count = self.pauses.get() + 1;
            self.pauses.set(count);
            if count == 2 {
                self.held.borrow_mut().clear();
            }
        }
        fn put_power_back(&self, _: &Path) {
            self.power.set(true);
        }
    }
    let commands = DelayedEnd {
        held,
        pauses: Cell::new(0),
        power: Cell::new(false),
    };
    Manager::new(&layout, &commands)
        .stop(&[Component::Engine])
        .unwrap();
    assert_eq!(commands.pauses.get(), 2);
    assert!(commands.power.get());
}

#[test]
fn windows_stop_returns_still_running_when_program_does_not_release_lock() {
    let (_scratch, layout) = installed(
        System::Windows,
        "win-stop-stuck",
        &task_scheduler("running"),
        &[Component::Engine],
    );
    let _held = running_programs(&layout);
    let recorder = task_scheduler("running");
    let error = Manager::new(&layout, &recorder)
        .stop(&[Component::Engine])
        .unwrap_err();
    assert!(matches!(error, Error::StillRunning), "{error}");
    assert_eq!(
        recorder.pauses.borrow().len(),
        (END_WAIT.as_millis() / END_POLL.as_millis()) as usize
    );
}

#[test]
fn service_uninstall_removes_definitions_when_stopping_fails_and_reports_first_error() {
    for system in [System::Macos, System::Linux, System::Windows] {
        let (_scratch, layout) = installed(
            system,
            &format!("uninstall-stop-fail-{}", system.name()),
            &Recorder::answering(|call| {
                if call[0] == "powershell.exe" {
                    ok("stopped")
                } else {
                    ok("")
                }
            }),
            &[Component::Engine],
        );
        let link = (system == System::Linux).then(|| {
            let link = wants_link(&layout);
            std::fs::write(&link, "").unwrap();
            link
        });
        let recorder = Recorder::answering(|call| match call {
            ["launchctl", "print", _] => ok("state = running\n"),
            ["powershell.exe", ..] => ok("running"),
            ["launchctl", "bootout", ..]
            | ["systemctl", "--user", "disable", ..]
            | ["schtasks", "/End", ..] => CommandOutput {
                success: false,
                stderr: "stop failed".to_owned(),
                ..no()
            },
            _ => ok(""),
        });
        let error = Manager::new(&layout, &recorder)
            .uninstall(&[Component::Engine])
            .unwrap_err();
        assert!(matches!(error, Error::Failed { .. }), "{system:?}: {error}");
        assert!(
            !layout.definition_file(Component::Engine).exists(),
            "{system:?}"
        );
        if let Some(link) = link {
            assert!(!link.exists());
        }
        assert_eq!(
            soyeht_platform::fs::uninstall_record(&layout.data).unwrap(),
            None
        );
    }
}
