use super::super::{
    tests::{Rig, Yes, linux_with_no_manager, save_machines},
    window_marks,
};
use super::*;
use soyeht_protocol::client_policy::SAVED_MACHINES_FILE;
use soyeht_service::System;
use std::{cell::RefCell, collections::BTreeSet};

const DELETE_AFTER: Options = Options {
    delete_data: true,
    delete_projects: true,
    list_projects: false,
    list_windows: false,
    yes: true,
    remove_app: true,
    detach: false,
    after: Some(42),
    log: None,
    saved_machines: Vec::new(),
    saved_more: 0,
};

/// A rig of a Mac whose app around the program is this profile's.
fn mac(label: &str) -> (Rig, Yes, PathBuf) {
    let mut rig = Rig::new(label);
    rig.layout.system = System::Macos;
    let folder = rig.root.join("Soyeht Next.app/Contents/MacOS");
    fs::create_dir_all(&folder).unwrap();
    let executable = folder.join("soyeht");
    fs::write(&executable, "program").unwrap();
    let commands = Yes {
        bundle_id: rig.layout.profile.macos_app_id.to_owned(),
        ..Yes::default()
    };
    (rig, commands, executable)
}

fn log_of(rig: &Rig) -> PathBuf {
    log_file(&rig.root.join("logs"), "prod", 42)
}

/// A run of a program a window started, whose log already holds a line.
fn ran_telling(
    rig: &Rig,
    commands: &Yes,
    executable: &Path,
    ended: io::Result<bool>,
    alert: bool,
) -> Result<Value> {
    ran_with(rig, commands, executable, &DELETE_AFTER, ended, alert)
}

fn ran_with(
    rig: &Rig,
    commands: &Yes,
    executable: &Path,
    options: &Options,
    ended: io::Result<bool>,
    alert: bool,
) -> Result<Value> {
    let log = log_of(rig);
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "what the run printed").unwrap();
    run(
        &rig.layout,
        commands,
        options,
        (&rig.root.join("base"), Duration::ZERO),
        executable,
        |pid, _| {
            assert_eq!(pid, 42);
            ended
        },
        &Telling {
            log: &log,
            alert,
            handed: false,
        },
    )
}

fn ran(rig: &Rig, commands: &Yes, executable: &Path, ended: io::Result<bool>) -> Result<Value> {
    ran_telling(rig, commands, executable, ended, true)
}

/// Nobody reads a warning off a run a window started: a message shows it, and the log stays
/// only when none can.
#[test]
fn a_warning_is_shown_and_the_log_stays_only_when_no_message_can_be() {
    let (rig, commands, _) = linux_with_no_manager("warned");
    let options = Options {
        remove_app: false,
        ..DELETE_AFTER
    };
    let executable = rig.root.join("soyeht");
    let result = ran_with(&rig, &commands, &executable, &options, Ok(true), true).unwrap();
    let warning = result["warning"].as_str().unwrap();
    let shown = commands.asked.borrow().join("\n");
    assert!(
        shown.contains(warning) && shown.contains(UNINSTALL_DONE_TITLE),
        "{shown}"
    );
    assert!(!log_of(&rig).exists());

    let (rig, mut commands, _) = linux_with_no_manager("warned-silent");
    let executable = rig.root.join("soyeht");
    commands.down = &["systemctl", "zenity", "kdialog", "notify-send"];
    ran_with(&rig, &commands, &executable, &options, Ok(true), true).unwrap();
    assert!(log_of(&rig).is_file());
}

/// A notification returns once queued, so a session with no dialog tool keeps the log of a run
/// that left something to do, and the notification says where it is. News alone needs none.
#[test]
fn a_notification_keeps_the_log_only_when_something_stayed() {
    for listed in [true, false] {
        let (rig, mut commands, _) = linux_with_no_manager(&format!("notified-{listed}"));
        if listed {
            save_machines(&rig, "desktop");
        }
        commands.down = &["systemctl", "zenity", "kdialog"];
        let options = Options {
            remove_app: false,
            ..DELETE_AFTER
        };
        let executable = rig.root.join("soyeht");
        ran_with(&rig, &commands, &executable, &options, Ok(true), true).unwrap();
        let log = log_of(&rig);
        assert_eq!(log.is_file(), listed);
        let named = format!("{UNINSTALL_LOG} {}", log.display());
        let asked = commands.asked.borrow();
        let notification = asked.iter().find(|call| call.starts_with("notify-send"));
        let notification = notification.unwrap();
        for said in [UNINSTALL_STILL_LISTED, &named] {
            assert_eq!(notification.contains(said), listed, "{notification}");
        }
    }
}

/// A machine that did not answer the window keeps this computer listed, which only an alert tells
/// a person who is not at a terminal.
#[test]
fn a_run_of_a_window_says_which_computers_still_list_this_one() {
    let (rig, commands, executable) = mac("listed");
    save_machines(&rig, "mac");
    ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert!(told(&commands, UNINSTALL_STILL_LISTED));
    assert!(told(&commands, "studio, nas"));
    assert!(!told(&commands, UNINSTALL_LOG), "the log goes");
    assert!(!log_of(&rig).exists());
}

/// The window revokes once the uninstall is under way, and the run after it can still refuse:
/// the message and the kept log name the computers that no longer list this one.
#[test]
fn a_run_that_refuses_late_names_the_computers_already_left() {
    let (rig, commands, executable) = mac("late");
    // The window was asked with studio and nas saved, and has taken studio off.
    save_machines(&rig, "mac");
    let file = rig.layout.data.join(SAVED_MACHINES_FILE);
    let text = fs::read_to_string(&file).unwrap().replace("studio", "nas");
    fs::write(&file, text).unwrap();
    let options = Options {
        saved_machines: vec!["studio".into(), "nas".into()],
        ..DELETE_AFTER
    };
    let note = format!("{UNINSTALL_MACHINES_LEFT} studio");
    let refused = [
        (Ok(false), UNINSTALL_STILL_OPEN),
        (Err(io::Error::other("no such wait")), UNINSTALL_FAILED),
    ];
    for (ended, message) in refused {
        commands.asked.borrow_mut().clear();
        let error = ran_with(&rig, &commands, &executable, &options, ended, true).unwrap_err();
        assert!(
            told(&commands, message) && told(&commands, &note),
            "{message}"
        );
        assert!(error.to_string().ends_with(&note), "{error}");
        assert!(log_of(&rig).exists());
    }
    // The names a run could not pass on are counted: of three more, the two saved now stayed.
    let options = Options {
        saved_machines: vec!["studio".into()],
        saved_more: 3,
        ..DELETE_AFTER
    };
    let more = UNINSTALL_MACHINES_MORE.replace("{n}", "1");
    commands.asked.borrow_mut().clear();
    let error = ran_with(&rig, &commands, &executable, &options, Ok(false), true).unwrap_err();
    assert!(error.to_string().ends_with(&more), "{error}");
    assert!(told(&commands, &format!("{note} {more}")));
    // Nothing was left when every machine saved then is saved still.
    let options = Options {
        saved_machines: vec!["nas".into()],
        ..DELETE_AFTER
    };
    commands.asked.borrow_mut().clear();
    ran_with(&rig, &commands, &executable, &options, Ok(false), true).unwrap_err();
    assert!(!told(&commands, UNINSTALL_MACHINES_LEFT));
    // A file that cannot be read any more may have lost any of them.
    fs::write(&file, "{").unwrap();
    commands.asked.borrow_mut().clear();
    ran_with(&rig, &commands, &executable, &options, Ok(false), true).unwrap_err();
    assert!(told(&commands, UNINSTALL_MACHINES_MAYBE_LEFT));
}

/// The refusals the run itself comes to, after the window: each names them too.
#[cfg(unix)]
#[test]
fn a_run_that_stops_in_the_removal_names_the_computers_already_left() {
    let left_studio = || Options {
        saved_machines: vec!["studio".into()],
        ..DELETE_AFTER
    };
    let note = format!("{UNINSTALL_MACHINES_LEFT} studio");
    let refused = |rig: &Rig, commands: &Yes, executable: &Path, message: &str| {
        let error =
            ran_with(rig, commands, executable, &left_studio(), Ok(true), true).unwrap_err();
        assert!(
            told(commands, message) && told(commands, &note),
            "{message}"
        );
        assert!(error.to_string().ends_with(&note), "{error}");
        assert!(log_of(rig).exists());
    };
    // The app is not this profile's: nothing changes.
    let (rig, _, executable) = mac("late-unchanged");
    refused(&rig, &Yes::default(), &executable, UNINSTALL_FAILED);

    let (rig, commands, executable) = mac("late-window");
    let window = soyeht_platform::fs::announce_window(&window_marks(&rig.layout), 7).unwrap();
    refused(&rig, &commands, &executable, UNINSTALL_OTHER_WINDOW);
    drop(window);

    let (rig, commands, executable) = mac("late-partly");
    let _engine = rig.engine_answers();
    refused(&rig, &commands, &executable, UNINSTALL_PARTLY);
}

#[test]
fn a_long_list_of_machines_is_passed_on_in_part_and_counted() {
    let (rig, commands, executable) = mac("many");
    let records: Vec<Value> = (0..machines::NAMES_SAID + 3)
        .map(|at| json!({ "id": at.to_string(), "name": format!("m{at}"), "route": "paired" }))
        .collect();
    fs::create_dir_all(&rig.layout.data).unwrap();
    let file = rig.layout.data.join(SAVED_MACHINES_FILE);
    fs::write(file, serde_json::to_vec(&records).unwrap()).unwrap();
    let passed = RefCell::new(Vec::new());
    let options = Options {
        detach: true,
        ..DELETE_AFTER
    };
    let base = rig.root.join("base");
    let log = log_of(&rig);
    start(
        &rig.layout,
        &commands,
        &options,
        &base,
        &executable,
        &log,
        |_, arguments, _| {
            passed.borrow_mut().extend(
                arguments
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned()),
            );
            Ok(())
        },
    )
    .unwrap();
    // The same bound holds for the names a finished run says, here all of them.
    let all: Vec<String> = (0..machines::NAMES_SAID + 3)
        .map(|at| format!("m{at}"))
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let more = UNINSTALL_MACHINES_MORE.replace("{n}", "3");
    let last = machines::NAMES_SAID - 1;
    assert!(said_names(&all, 0).ends_with(&format!("m{last} {more}")));
    assert_eq!(said_names(&[], 3), more);
    let passed = passed.into_inner();
    let named = passed
        .iter()
        .filter(|argument| *argument == "--saved-machine")
        .count();
    assert_eq!(named, machines::NAMES_SAID);
    assert_eq!(passed[passed.len() - 2..], ["--saved-more", "3"]);
}

/// Whether one of the commands run was an alert that said `text`.
fn told(commands: &Yes, text: &str) -> bool {
    commands
        .asked
        .borrow()
        .iter()
        .any(|call| call.starts_with("/usr/bin/osascript") && call.contains(text))
}

#[test]
fn the_program_it_starts_waits_for_the_window_and_logs_in_a_private_folder() {
    let (rig, commands, executable) = mac("start");
    save_machines(&rig, "mac");
    let started = RefCell::new(None);
    let options = Options {
        detach: true,
        ..DELETE_AFTER
    };
    let answer = start(
        &rig.layout,
        &commands,
        &options,
        &rig.root.join("base"),
        &executable,
        &log_of(&rig),
        |program, arguments, log| {
            let arguments: Vec<String> = arguments
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            *started.borrow_mut() = Some((program.to_owned(), arguments, log.to_owned()));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(answer["detached"], json!(true));
    let (program, arguments, log) = started.into_inner().unwrap();
    assert_eq!(program, executable);
    let data = rig.layout.data.display().to_string();
    assert_eq!(
        arguments,
        [
            "--profile",
            "prod",
            "--data-dir",
            &data,
            "uninstall",
            "--after",
            "42",
            "--delete-data",
            "--delete-projects",
            "--yes",
            "--remove-app",
            "--saved-machine",
            "studio",
            "--saved-machine",
            "nas",
        ]
    );
    assert_eq!(log, log_of(&rig));
    assert!(soyeht_platform::fs::dir_is_owner_only(log.parent().unwrap()).unwrap());
    assert!(rig.layout.data.join("soyeht.db").is_file());
}

#[test]
fn what_the_detached_run_would_refuse_is_refused_before_the_window_quits() {
    let (mut rig, commands, executable) = mac("preflight");
    let spawn = |_: &Path, _: &[&OsStr], _: &Path| -> io::Result<()> { panic!("started") };
    let options = Options {
        detach: true,
        ..DELETE_AFTER
    };
    let base = rig.root.join("base");
    let foreign = Yes::default();
    let log = log_of(&rig);
    assert!(
        start(
            &rig.layout,
            &foreign,
            &options,
            &base,
            &executable,
            &log,
            spawn
        )
        .is_err()
    );
    rig.layout.data = rig.root.join("elsewhere-next");
    fs::create_dir_all(&rig.layout.data).unwrap();
    assert!(
        start(
            &rig.layout,
            &commands,
            &options,
            &base,
            &executable,
            &log,
            spawn
        )
        .is_err()
    );
}

#[test]
fn a_window_that_stays_open_changes_nothing_and_the_person_is_told() {
    let (rig, commands, executable) = mac("open");
    assert!(ran(&rig, &commands, &executable, Ok(false)).is_err());
    assert!(told(&commands, UNINSTALL_STILL_OPEN));
    assert!(told(&commands, &log_of(&rig).display().to_string()));
    assert_eq!(commands.asked.borrow().len(), 1);
    assert!(rig.layout.data.join("soyeht.db").is_file());
    assert!(log_of(&rig).is_file());
}

#[test]
fn after_the_window_ends_the_data_goes_and_the_app_goes_to_the_trash_last() {
    let (rig, mut commands, executable) = mac("done");
    commands.account = Some(rig.layout.home.clone());
    let result = ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert_eq!(result["dataDeleted"], json!(true));
    assert_eq!(result["appRemoved"], json!(true));
    assert!(!rig.layout.data.exists());
    let calls = commands.asked.borrow();
    assert!(calls.last().unwrap().starts_with("/usr/bin/trash "));
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("/usr/bin/osascript"))
    );
    assert!(!log_of(&rig).parent().unwrap().exists(), "nothing to say");
    // The rig is asked to put the power settings back, and no program to end.
    assert_eq!(
        *commands.reached.borrow(),
        [format!("power {}", rig.layout.data.display())]
    );
}

#[test]
fn what_stayed_of_the_data_is_said_and_the_app_still_goes() {
    let (rig, mut commands, executable) = mac("left");
    commands.account = Some(rig.layout.home.clone());
    commands.locked = true;
    ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert!(told(&commands, UNINSTALL_LEFT_BEHIND));
    assert!(told(&commands, "Keychain"));
    assert!(log_of(&rig).is_file());
    let calls = commands.asked.borrow();
    assert!(calls.iter().any(|call| call.starts_with("/usr/bin/trash ")));
}

#[test]
fn what_was_left_alone_is_said_too_and_then_the_log_goes() {
    let (rig, mut commands, executable) = mac("skipped");
    let result = ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert!(result[SKIPPED].is_string());
    assert!(told(&commands, UNINSTALL_SKIPPED));
    assert!(told(&commands, "were left alone"));
    assert!(!told(&commands, &log_of(&rig).display().to_string()));
    assert!(!log_of(&rig).exists());

    // With no way to show a message, the log is how the person is told.
    commands.down = &["/usr/bin/osascript"];
    ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert!(log_of(&rig).is_file());
}

#[test]
fn an_uninstall_that_finishes_removes_the_logs_earlier_runs_kept() {
    let (rig, commands, executable) = mac("earlier");
    let folder = log_of(&rig).parent().unwrap().to_owned();
    fs::create_dir_all(&folder).unwrap();
    let put = |name: &str| fs::write(folder.join(name), "kept").unwrap();
    let there = || -> Vec<String> {
        let entries = fs::read_dir(&folder).unwrap().flatten();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        BTreeSet::from_iter(names).into_iter().collect()
    };
    let others = ["dev-3.log", "prod-.log", "prod-notes.log"];
    for name in ["prod-1.log", "prod-2.log"].iter().chain(&others) {
        put(name);
    }
    // A run that did not finish keeps every log.
    ran(&rig, &commands, &executable, Ok(false)).unwrap_err();
    assert_eq!(there().len(), 6);
    ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert_eq!(there(), others);
    // So does one at a terminal that left something behind, and one that did not removes them.
    put("prod-7.log");
    let base = rig.root.join("logs");
    forget_after(&json!({ LEFT_BEHIND: ["Keychain"] }), &base, "prod");
    assert_eq!(there().len(), 4);
    forget_after(&json!({}), &base, "prod");
    assert_eq!(there(), others);
}

#[test]
fn a_run_at_a_terminal_raises_no_alert() {
    let (rig, commands, executable) = mac("terminal");
    assert!(ran_telling(&rig, &commands, &executable, Ok(false), false).is_err());
    ran_telling(&rig, &commands, &executable, Ok(true), false).unwrap();
    let calls = commands.asked.borrow();
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("/usr/bin/osascript"))
    );
}

#[test]
fn an_app_that_cannot_be_moved_is_said_and_one_that_is_not_ours_stops_it_all() {
    let (rig, mut commands, executable) = mac("trash");
    commands.trash_fails = true;
    commands.account = Some(rig.layout.home.clone());
    commands.locked = true;
    let error = ran(&rig, &commands, &executable, Ok(true))
        .unwrap_err()
        .to_string();
    assert!(error.contains("Keychain"), "{error}");
    assert!(told(&commands, UNINSTALL_APP_LEFT));
    assert!(told(&commands, "Keychain"), "what else stayed is said too");
    assert!(!rig.layout.data.exists(), "the rest was done");

    let (rig, _, executable) = mac("notours");
    let foreign = Yes::default();
    assert!(ran(&rig, &foreign, &executable, Ok(true)).is_err());
    assert!(told(&foreign, UNINSTALL_FAILED));
    assert!(rig.layout.data.join("soyeht.db").is_file());
}

#[cfg(unix)]
#[test]
fn a_run_that_stopped_part_way_says_what_was_done_and_not_only_that_it_failed() {
    let (rig, commands, executable) = mac("partly");
    // A program that keeps answering: the services are unregistered and the data stays.
    let _engine = rig.engine_answers();
    assert!(ran(&rig, &commands, &executable, Ok(true)).is_err());
    assert!(told(&commands, UNINSTALL_PARTLY));
    assert!(told(&commands, UNINSTALL_PARTLY_DATA));
    assert!(!told(&commands, UNINSTALL_FAILED));
}

#[test]
fn a_window_opened_while_the_run_waited_stops_it_and_nothing_changes() {
    let (rig, commands, executable) = mac("another");
    let window = soyeht_platform::fs::announce_window(&window_marks(&rig.layout), 7).unwrap();
    assert!(ran(&rig, &commands, &executable, Ok(true)).is_err());
    assert!(told(&commands, &format!("{UNINSTALL_OTHER_WINDOW} 7")));
    let calls = commands.asked.borrow().join("\n");
    assert!(
        !calls.contains("launchctl") && !calls.contains("/usr/bin/trash"),
        "{calls}"
    );
    assert!(commands.reached.borrow().is_empty());
    assert!(rig.layout.data.join("soyeht.db").is_file());
    drop(window);
}

#[test]
fn a_run_a_terminal_handed_over_gives_time_to_read_and_keeps_its_log() {
    let (rig, mut commands, executable) = mac("handed");
    commands.account = Some(rig.layout.home.clone());
    let log = log_of(&rig);
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "what the run printed").unwrap();
    let result = run(
        &rig.layout,
        &commands,
        &DELETE_AFTER,
        (&rig.root.join("base"), Duration::ZERO),
        &executable,
        |_, _| Ok(true),
        &Telling {
            log: &log,
            alert: true,
            handed: true,
        },
    )
    .unwrap();
    assert_eq!(result["dataDeleted"], json!(true));
    // The terminal is gone: a message says how it ended, and then the log goes.
    assert!(told(&commands, UNINSTALL_DONE_TITLE));
    assert!(told(&commands, UNINSTALL_DONE_DELETED));
    assert!(!log.exists());
    assert_eq!(commands.reached.borrow()[0], "pause 5");
}

/// The terminal the command was typed in is often shown in a window: the run waits for the
/// person to close it, and gives up, changing nothing, on one that stays.
#[test]
fn a_handed_over_run_waits_for_the_window_to_close() {
    let run_handed = |rig: &Rig, commands: &Yes, executable: &Path| {
        let log = log_of(rig);
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        run(
            &rig.layout,
            commands,
            &DELETE_AFTER,
            (&rig.root.join("base"), Duration::ZERO),
            executable,
            |_, _| Ok(true),
            &Telling {
                log: &log,
                alert: true,
                handed: true,
            },
        )
    };
    let (rig, mut commands, executable) = mac("closes");
    commands.account = Some(rig.layout.home.clone());
    let window = soyeht_platform::fs::announce_window(&window_marks(&rig.layout), 7).unwrap();
    commands.window.replace(Some(window));
    let result = run_handed(&rig, &commands, &executable).unwrap();
    assert_eq!(result["dataDeleted"], json!(true));

    let (rig, commands, executable) = mac("stays");
    let window = soyeht_platform::fs::announce_window(&window_marks(&rig.layout), 9).unwrap();
    assert!(run_handed(&rig, &commands, &executable).is_err());
    assert!(told(&commands, &format!("{UNINSTALL_OTHER_WINDOW} 9")));
    // One wait to read, then every look.
    assert_eq!(commands.reached.borrow().len(), 1 + WINDOW_LOOKS as usize);
    assert!(rig.layout.data.join("soyeht.db").is_file());
    drop(window);
}

#[test]
fn windows_detached_run_leaves_no_log_on_success_and_writes_one_on_failure() {
    let mut rig = Rig::new("win-log");
    rig.layout.system = System::Windows;
    let executable = rig.root.join("soyeht.exe");
    fs::write(&executable, "program").unwrap();
    let commands = Yes::default();
    let log = log_of(&rig);
    let options = Options {
        detach: true,
        remove_app: false,
        ..DELETE_AFTER
    };
    start(
        &rig.layout,
        &commands,
        &options,
        &rig.root.join("base"),
        &executable,
        &log,
        |_, _, _| Ok(()),
    )
    .unwrap();
    assert!(!log.parent().unwrap().exists(), "no log folder on start");

    let run_options = Options {
        detach: false,
        ..options
    };
    let ends = |log: &Path, closed: bool| {
        run(
            &rig.layout,
            &commands,
            &run_options,
            (&rig.root.join("base"), Duration::ZERO),
            &executable,
            |_, _| Ok(closed),
            &Telling {
                log,
                alert: false,
                handed: false,
            },
        )
    };
    // Failure creates the log with details.
    assert!(ends(&log, false).is_err());
    let kept = fs::read_to_string(&log).unwrap();
    assert!(kept.contains(UNINSTALL_STILL_OPEN), "{kept}");

    // A later success leaves neither its own log nor the earlier one or folder.
    ends(&log_file(&rig.root.join("logs"), "prod", 43), true).unwrap();
    assert!(!log.parent().unwrap().exists());
}

#[test]
fn app_kept_is_shown_in_the_completion_notice_and_kept_in_the_log_when_no_alert_can_show() {
    let setup = |label: &str| {
        let mut rig = Rig::new(label);
        rig.layout.system = System::Linux;
        let base = rig.root.join("base");
        let programs = base
            .join(soyeht_protocol::data_directory::APPIMAGE_FOLDER)
            .join("programs");
        fs::create_dir_all(&programs).unwrap();
        let executable = programs.join("soyeht");
        fs::write(&executable, "program").unwrap();
        // The dev profile still has a registered unit pointing into the copied programs.
        let engine = programs.join("soyeht-engine");
        fs::write(&engine, "program").unwrap();
        let units = rig.layout.home.join(".config/systemd/user");
        fs::create_dir_all(&units).unwrap();
        let dev_unit = units.join(soyeht_protocol::profile::DEV.engine_systemd_unit);
        fs::write(
            &dev_unit,
            format!("[Unit]\nConditionPathExists={}\n", engine.display()),
        )
        .unwrap();
        (rig, executable)
    };

    let (rig, executable) = setup("app-kept-shown");
    let commands = Yes::default();
    let result = ran(&rig, &commands, &executable, Ok(true)).unwrap();
    let kept = result["appKept"].as_str().unwrap();
    let shown = commands.asked.borrow().join("\n");
    assert!(
        shown.contains(kept) && shown.contains(UNINSTALL_DONE_TITLE),
        "{shown}"
    );
    assert!(!log_of(&rig).exists());

    let (rig, executable) = setup("app-kept-silent");
    let commands = Yes {
        down: &["zenity", "kdialog", "notify-send"],
        ..Yes::default()
    };
    ran(&rig, &commands, &executable, Ok(true)).unwrap();
    assert!(log_of(&rig).is_file());
}

#[test]
fn left_behind_notice_still_includes_warning_and_app_kept() {
    let rig = Rig::new("left-with-notices");
    let log = log_of(&rig);
    let value = json!({
        LEFT_BEHIND: ["unpacked folder"],
        "warning": "units will drop at next login",
        "appKept": "copied app kept for dev",
    });
    let shown = RefCell::new(String::new());
    say_end(
        &value,
        &DELETE_AFTER,
        &Telling {
            log: &log,
            alert: true,
            handed: false,
        },
        "prod",
        |_, _, _, _| panic!("expected failing notice"),
        |text| *shown.borrow_mut() = text.to_owned(),
    );
    let shown = shown.into_inner();
    for expected in [
        UNINSTALL_LEFT_BEHIND,
        "unpacked folder",
        "units will drop at next login",
        "copied app kept for dev",
    ] {
        assert!(shown.contains(expected), "{shown}");
    }
}
