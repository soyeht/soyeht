use super::super::tests::{Rig, Yes};
use super::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};

const PTYD: &str = soyeht_protocol::profile::PROD.ptyd_systemd_unit;
const ENGINE: &str = soyeht_protocol::profile::PROD.engine_systemd_unit;

/// The `/proc/self/cgroup` of a process in the user manager's unit `unit`.
fn in_unit(unit: &str) -> String {
    format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}\n")
}

#[test]
fn a_command_the_uninstall_would_end_is_told_from_one_it_would_not() {
    let units = [PTYD, ENGINE];
    let way = |system, cgroup: &str, supervisor| {
        way(system, cgroup, units, [supervisor, None], &[30, 20])
    };
    // In a unit of the profile, whoever the parents are (a multiplexer outlives its shell).
    for unit in units {
        assert_eq!(way(System::Linux, &in_unit(unit), None), Way::Unit);
    }
    // Another profile's unit and a desktop's scope are not this profile's units.
    let dev = soyeht_protocol::profile::DEV.ptyd_systemd_unit;
    for other in [dev, "app-gnome-terminal.scope"] {
        assert_eq!(way(System::Linux, &in_unit(other), Some(7)), Way::Stays);
    }
    // A supervisor the window started is found by the parents.
    for system in [System::Linux, System::Macos] {
        assert_eq!(way(system, "", Some(20)), Way::Session);
        assert_eq!(way(system, "", Some(7)), Way::Stays);
        assert_eq!(way(system, "", None), Way::Stays);
    }
    assert_eq!(way(System::Windows, "", Some(20)), Way::Stuck);
    assert_eq!(way(System::Windows, "", Some(7)), Way::Stays);
}

/// What an agent's shell tool runs is below the engine, not the supervisor.
#[test]
fn a_command_below_the_engine_is_handed_over_too() {
    let units = [PTYD, ENGINE];
    for system in [System::Linux, System::Macos] {
        let below = way(system, "", units, [Some(7), Some(30)], &[30, 20]);
        assert_eq!(below, Way::Session);
    }
    let terminal = Terminal::new("engine-holder");
    let data = &terminal.rig.layout.data;
    assert_eq!(holders(data), [None, None]);
    let _engine =
        soyeht_platform::fs::lock_singleton(data, soyeht_platform::fs::ENGINE_LOCK).unwrap();
    assert_eq!(holders(data), [None, Some(std::process::id())]);
}

/// What a session would have been started with.
type Started = RefCell<Option<(PathBuf, Vec<String>, PathBuf)>>;

/// A Linux rig with a terminal's command about to hand over, deleting the data.
struct Terminal {
    rig: Rig,
    started: Started,
    said: RefCell<Vec<u8>>,
    spawn_fails: Cell<bool>,
}

impl Terminal {
    fn new(label: &str) -> Self {
        let mut rig = Rig::new(label);
        rig.layout.system = System::Linux;
        Self {
            rig,
            started: RefCell::default(),
            said: RefCell::default(),
            spawn_fails: Cell::new(false),
        }
    }

    fn log(&self) -> PathBuf {
        detached::log_file(&self.rig.root.join("logs"), "prod", std::process::id())
    }

    fn said(&self) -> String {
        String::from_utf8(self.said.borrow().clone()).unwrap()
    }

    fn hand_over(&self, from: Way, commands: &Yes, answer: &str) -> Result<Value> {
        self.said.borrow_mut().clear();
        let options = Options {
            delete_data: true,
            ..Options::default()
        };
        let base = self.rig.root.join("base");
        let mut said = self.said.borrow_mut();
        hand_over(
            from,
            &self.rig.layout,
            commands,
            &options,
            (
                &base,
                Path::new("/opt/next/soy$eht"),
                &self.rig.root.join("logs"),
            ),
            (|_| Ok(answer.to_owned()), &mut *said),
            |program, arguments, log| {
                if self.spawn_fails.get() {
                    return Err(io::Error::other("cannot start"));
                }
                let arguments = arguments
                    .iter()
                    .map(|argument| argument.to_string_lossy().into_owned())
                    .collect();
                *self.started.borrow_mut() = Some((program.to_owned(), arguments, log.to_owned()));
                Ok(())
            },
        )
    }

    /// The arguments of the run that is to follow this process.
    fn run_arguments(&self) -> Vec<String> {
        let pid = std::process::id().to_string();
        [
            "--profile",
            "prod",
            "--data-dir",
            &self.rig.layout.data.display().to_string(),
            "uninstall",
            "--after",
            &pid,
            "--delete-data",
            "--yes",
            "--log",
            &self.log().display().to_string(),
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// Nothing was unregistered, ended, deleted or recorded.
    fn untouched(&self) {
        assert!(self.rig.layout.data.join("soyeht.db").is_file());
        assert_eq!(
            soyeht_platform::fs::uninstall_record(&self.rig.layout.data).unwrap(),
            None
        );
    }
}

#[test]
fn from_a_unit_the_run_is_a_unit_of_its_own_and_nothing_happens_here() {
    let terminal = Terminal::new("unit");
    let commands = Yes::default();
    let answer = terminal.hand_over(Way::Unit, &commands, "prod\n").unwrap();
    assert_eq!(answer["handedOver"], json!(true));
    let log = terminal.log();
    let pid = std::process::id();
    let folders: String = ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"]
        .iter()
        .map(|name| {
            let value = std::env::var(name).unwrap_or_default();
            format!(" --setenv={name}={value}")
        })
        .collect();
    let expected = format!(
        "systemd-run --user --collect --quiet --unit=soyeht-next-uninstall-{pid} \
         --property=StandardOutput=append:{log} --property=StandardError=append:{log}{folders} \
         -- /opt/next/soy$eht {}",
        terminal.run_arguments().join(" "),
        log = log.display()
    );
    assert_eq!(*commands.asked.borrow(), [expected]);
    assert!(commands.reached.borrow().is_empty());
    assert!(terminal.started.borrow().is_none());
    assert!(soyeht_platform::fs::dir_is_owner_only(log.parent().unwrap()).unwrap());
    assert!(log.is_file());
    assert!(terminal.said().contains(&log.display().to_string()));
    terminal.untouched();
}

#[test]
fn an_argument_keeps_its_dollar_signs() {
    let commands = Yes::default();
    in_a_unit(
        &commands,
        7,
        Path::new("/p"),
        &[OsStr::new("/data/$HOME")],
        Path::new("/log"),
    )
    .unwrap();
    assert!(commands.asked.borrow()[0].ends_with("-- /p /data/$$HOME"));
}

#[test]
fn from_a_session_the_run_is_started_in_one_of_its_own() {
    let terminal = Terminal::new("session");
    let commands = Yes::default();
    terminal.hand_over(Way::Session, &commands, "prod").unwrap();
    let (program, arguments, log) = terminal.started.borrow().clone().unwrap();
    assert_eq!(program, Path::new("/opt/next/soy$eht"));
    assert_eq!(arguments, terminal.run_arguments());
    assert_eq!(log, terminal.log());
    assert!(terminal.said().contains(&log.display().to_string()));
    assert!(commands.asked.borrow().is_empty());
    terminal.untouched();
}

#[test]
fn what_cannot_be_handed_over_changes_nothing() {
    let terminal = Terminal::new("refused");
    let refusal = |from, commands: &Yes, answer: &str| {
        let error = terminal.hand_over(from, commands, answer).unwrap_err();
        assert!(terminal.started.borrow().is_none());
        assert!(terminal.said().is_empty(), "{}", terminal.said());
        assert!(commands.reached.borrow().is_empty());
        terminal.untouched();
        error.to_string()
    };
    let stuck = refusal(Way::Stuck, &Yes::default(), "prod");
    assert!(stuck.contains("outside Soyeht"), "{stuck}");
    let unconfirmed = refusal(Way::Unit, &Yes::default(), "no");
    assert!(unconfirmed.contains("Not confirmed"), "{unconfirmed}");
    // No user manager to start the run with.
    let no_run = Yes {
        down: &["systemd-run"],
        ..Yes::default()
    };
    let error = refusal(Way::Unit, &no_run, "prod");
    assert!(error.contains("nothing was changed"), "{error}");
    assert!(!terminal.log().exists());
    // Spawning a detached session fails.
    terminal.spawn_fails.set(true);
    let error = refusal(Way::Session, &Yes::default(), "prod");
    assert!(error.contains("cannot start"), "{error}");
    assert!(!terminal.log().exists());
    terminal.spawn_fails.set(false);
    // A unit is registered and the manager cannot be asked about it.
    let unit = terminal
        .rig
        .layout
        .home
        .join(".config/systemd/user")
        .join(PTYD);
    fs::create_dir_all(unit.parent().unwrap()).unwrap();
    fs::write(&unit, "[Unit]\n").unwrap();
    let no_bus = Yes {
        down: &["systemctl"],
        ..Yes::default()
    };
    let error = refusal(Way::Unit, &no_bus, "prod");
    assert!(error.contains("nothing was changed"), "{error}");
    assert_eq!(
        *no_bus.asked.borrow(),
        ["systemctl --user show-environment"]
    );
    assert!(unit.is_file());
}

#[test]
fn with_a_window_open_the_terminal_is_not_said_to_close_shortly() {
    let log = Path::new("/state/prod-4.log");
    let waits = announcement(true, log);
    assert!(waits.contains("Close the Soyeht window") && waits.contains("5 minutes"));
    assert!(!waits.contains("in a few seconds"), "{waits}");
    // A server with no desktop shows no message: the log is where the result is.
    assert!(waits.contains("Where none can be shown") && waits.ends_with("/state/prod-4.log"));
    assert!(announcement(false, log).contains("close in a few seconds"));
}

#[test]
fn a_closed_terminal_after_the_start_still_reports_handed_over() {
    struct Closed;
    impl Write for Closed {
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let terminal = Terminal::new("closed-terminal");
    let options = Options {
        delete_data: true,
        ..Options::default()
    };
    let root = &terminal.rig.root;
    let answer = hand_over(
        Way::Session,
        &terminal.rig.layout,
        &Yes::default(),
        &options,
        (
            &root.join("base"),
            Path::new("/opt/next/soyeht"),
            &root.join("logs"),
        ),
        (|_| Ok("prod".to_owned()), Closed),
        |_, _, _| Ok(()),
    );
    assert_eq!(answer.unwrap()["handedOver"], json!(true));
}
