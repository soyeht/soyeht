use super::*;
use crate::uninstall_commands::{
    LEFT_BEHIND, Options, complete,
    tests::{Rig, Yes},
};
use soyeht_protocol::profile::PROD;
use soyeht_service::{CommandOutput, System};
use std::{cell::RefCell, fs};

/// A Mac with the app of the profile in the rig's folder and a helper whose folders are beside it.
/// It runs nothing: it records each command and answers as the programs would.
struct Mac {
    rig: Rig,
    /// The engine's `--remove-power-helper` succeeds.
    removes: bool,
    /// The app's `--unregister-power-helper` succeeds.
    unregisters: bool,
    asked: RefCell<Vec<String>>,
    pauses: RefCell<u32>,
}

impl Mac {
    fn new(label: &str, ran: bool) -> Self {
        let mut rig = Rig::new(label);
        rig.layout.system = System::Macos;
        let mac = Self {
            rig,
            removes: false,
            unregisters: true,
            asked: RefCell::default(),
            pauses: RefCell::default(),
        };
        let programs = mac.executable();
        fs::create_dir_all(programs.parent().unwrap()).unwrap();
        fs::write(programs, "soyeht").unwrap();
        if ran {
            for folder in mac.folders() {
                fs::create_dir_all(folder).unwrap();
            }
        }
        mac
    }

    fn executable(&self) -> PathBuf {
        let app = format!("{}.app", PROD.mac_app_name);
        self.rig.root.join(app).join("Contents/MacOS/soyeht")
    }

    /// The socket's folder, the marker's and the log's.
    fn folders(&self) -> Vec<PathBuf> {
        ["run", "db", "log"]
            .map(|parent| self.rig.root.join(parent).join(PROD.powerd_launchd_label))
            .to_vec()
    }

    /// The commands after the bundle's identifier was read, each as its file name and arguments.
    fn programs(&self) -> Vec<String> {
        let asked = self.asked.borrow();
        let programs = asked.iter().filter(|line| !line.contains("plutil"));
        programs
            .map(|line| line.replace('\\', "/"))
            .map(|line| line.rsplit("/Contents/MacOS/").next().unwrap().to_owned())
            .collect()
    }

    fn forget(&self) -> Vec<String> {
        forget(&self.rig.layout, self, &self.executable())
    }
}

impl Commands for Mac {
    fn run(&self, program: &str, arguments: &[&str]) -> soyeht_service::Result<CommandOutput> {
        let line = [&[program], arguments].concat().join(" ");
        self.asked.borrow_mut().push(line);
        let success = if arguments.contains(&REMOVE_ARGUMENT) {
            if self.removes {
                // What a helper deletes while it runs.
                for folder in &self.folders()[1..] {
                    fs::remove_dir(folder).unwrap_or_default();
                }
            }
            self.removes
        } else if arguments.contains(&UNINSTALL_UNREGISTER_HELPER_FLAG) {
            self.unregisters
        } else {
            true
        };
        Ok(CommandOutput {
            success,
            stdout: format!("{}\n", PROD.macos_app_id),
            ..CommandOutput::default()
        })
    }

    fn power_helper_folders(&self, _label: &str) -> Vec<PathBuf> {
        self.folders()
    }

    fn pause(&self, _duration: Duration) {
        *self.pauses.borrow_mut() += 1;
        // A helper that was asked to stop takes its socket's folder with it.
        if self.removes {
            fs::remove_dir(&self.folders()[0]).unwrap_or_default();
        }
    }
}

fn run_of(lines: &[String]) -> [bool; 3] {
    ["did not confirm", "sudo rm -rf", "Login Items"]
        .map(|words| lines.iter().any(|line| line.contains(words)))
}

#[test]
fn the_engine_removes_the_helper_and_the_app_takes_its_registration_back() {
    let mut mac = Mac::new("helper-gone", true);
    mac.removes = true;
    assert_eq!(mac.forget(), Vec::<String>::new());
    assert_eq!(
        mac.programs(),
        [
            "soyeht-engine --profile prod --remove-power-helper".to_owned(),
            format!("{} --unregister-power-helper", PROD.mac_app_name),
        ]
    );
    assert_eq!(
        *mac.pauses.borrow(),
        1,
        "one look for the last folder to go"
    );
    assert!(mac.folders().iter().all(|folder| !folder.exists()));
}

#[test]
fn a_helper_that_was_never_registered_leaves_nothing_to_say() {
    let mac = Mac::new("helper-never", false);
    assert_eq!(mac.forget(), Vec::<String>::new());
    assert_eq!(mac.programs().len(), 2);
    assert_eq!(*mac.pauses.borrow(), 0);
}

#[test]
fn a_helper_that_waits_for_approval_is_unregistered_and_a_failure_to_is_said() {
    let mut mac = Mac::new("helper-waiting", false);
    assert_eq!(mac.forget(), Vec::<String>::new());
    mac.unregisters = false;
    assert_eq!(run_of(&mac.forget()), [false, false, true]);
}

/// No answer, or the answer `error` of a flag that cannot be cleared: the engine's run fails.
#[test]
fn a_helper_that_does_not_confirm_is_said_with_the_way_to_remove_what_it_left() {
    let mac = Mac::new("helper-mute", true);
    let said = mac.forget();
    assert_eq!(run_of(&said), [true, true, false], "{said:?}");
    let folders = mac.folders();
    let command = format!(
        "sudo rm -rf {} {} {}",
        folders[0].display(),
        folders[1].display(),
        folders[2].display()
    );
    assert!(said[1].ends_with(&command), "{said:?}");
    assert_eq!(
        *mac.pauses.borrow(),
        LOOKS,
        "waited for them, and no longer"
    );

    let mut mac = Mac::new("helper-stuck", true);
    mac.unregisters = false;
    assert_eq!(run_of(&mac.forget()), [true, true, true]);
    assert_eq!(*mac.pauses.borrow(), 0, "nothing stopped it");
}

#[test]
fn a_program_outside_the_app_runs_nothing_and_says_what_is_there() {
    let mac = Mac::new("helper-outside", true);
    let outside = mac.rig.root.join("soyeht");
    fs::write(&outside, "soyeht").unwrap();
    let said = forget(&mac.rig.layout, &mac, &outside);
    assert_eq!(run_of(&said), [true, true, true], "{said:?}");
    assert!(mac.asked.borrow().is_empty());

    let never = Mac::new("helper-outside-never", false);
    fs::write(&outside, "soyeht").unwrap();
    assert!(forget(&never.rig.layout, &never, &outside).is_empty());
}

#[test]
fn an_uninstall_removes_the_helper_after_the_services_and_reports_what_stayed() {
    let mac = Mac::new("helper-order", true);
    let commands = Yes {
        bundle_id: PROD.macos_app_id.to_owned(),
        helper_folders: mac.folders(),
        ..Yes::default()
    };
    let report = complete(
        &mac.rig.layout,
        &commands,
        &Options::default(),
        (&mac.rig.root.join("base"), Duration::ZERO),
        &mac.executable(),
        |_| Ok(String::new()),
    )
    .unwrap_or_else(|failure| panic!("{failure:?}"));
    assert!(
        report[LEFT_BEHIND].to_string().contains("sudo rm -rf"),
        "{report}"
    );
    let asked = commands.asked.borrow();
    let at = |words: &str| asked.iter().position(|line| line.contains(words)).unwrap();
    assert!(at("bootout") < at(REMOVE_ARGUMENT), "{asked:?}");
    assert!(at(REMOVE_ARGUMENT) < at(UNINSTALL_UNREGISTER_HELPER_FLAG));

    // No other system has a helper.
    let mut other = Mac::new("helper-linux", true);
    other.rig.layout.system = System::Linux;
    let commands = Yes {
        helper_folders: other.folders(),
        ..Yes::default()
    };
    let report = complete(
        &other.rig.layout,
        &commands,
        &Options::default(),
        (&other.rig.root.join("base"), Duration::ZERO),
        &other.executable(),
        |_| Ok(String::new()),
    )
    .unwrap_or_else(|failure| panic!("{failure:?}"));
    assert!(report.get(LEFT_BEHIND).is_none(), "{report}");
    assert!(!commands.asked.borrow().join("\n").contains("power-helper"));
}
