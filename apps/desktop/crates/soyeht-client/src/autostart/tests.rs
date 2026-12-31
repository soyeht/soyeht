use super::*;
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Lock {
    #[default]
    Free,
    /// Another window holds it.
    Held,
    Broken,
}

/// A host that records what is started and lets the test say what answers.
#[derive(Default)]
pub(super) struct Fake {
    engine_up: Cell<bool>,
    /// An uninstall ended the programs while the window was open.
    uninstalled: bool,
    /// An uninstall happened once this many pauses have passed.
    uninstalled_after: Option<u32>,
    supervisor_up: Cell<bool>,
    pub(super) missing: Vec<&'static str>,
    pub(super) lock: Lock,
    /// The lock is let go after this many pauses: the window that held it has failed and left.
    lock_freed_after: Option<u32>,
    spawn_fails: bool,
    /// The folder for the logs cannot be made.
    logs_fail: bool,
    /// The started program has already ended.
    exits: bool,
    /// The engine answers after this many pauses (with the lock held, from the start).
    pub(super) engine_after: Option<u32>,
    /// The engine answers once the lock has been tried, as when another window won the race.
    engine_after_lock: bool,
    stop_after: Option<u32>,
    /// The profile's services are registered to start at login.
    registered: bool,
    /// Only some of the services are registered (`registered` is then not set).
    partial: bool,
    pub(super) stale: bool,
    pub(super) repair_fails: bool,
    pub(super) repair_asked: Cell<u32>,
    /// The service manager refuses to start them.
    service_refuses: bool,
    /// The engine answers once the service has been asked to start.
    pub(super) engine_after_service: bool,
    pub(super) service_asked: Cell<u32>,
    /// How many times `service status` was asked, and whether it ever was before the start lock.
    status_asked: Cell<u32>,
    status_asked_without_lock: Cell<bool>,
    pauses: Cell<u32>,
    locked: Cell<bool>,
    started: RefCell<Vec<String>>,
    /// The supervisor each started program was told to restart.
    restart: RefCell<Vec<Option<PathBuf>>>,
    /// A `data-is-newer` note present before the start (cleared before asking or spawning).
    note_present: Cell<bool>,
    /// A `data-is-newer` note written once this many pauses have passed.
    note_after: Option<u32>,
}

impl Fake {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn started(&self) -> Vec<String> {
        self.started.borrow().clone()
    }
}

struct Child(bool);

impl Started for Child {
    fn exited(&mut self) -> bool {
        self.0
    }
}

impl Host for Fake {
    fn uninstalled(&self) -> bool {
        self.uninstalled
            || self
                .uninstalled_after
                .is_some_and(|after| self.pauses.get() >= after)
    }

    fn engine_reachable(&self) -> bool {
        self.engine_up.get()
            || (self.engine_after_service
                && (self.service_asked.get() > 0 || self.repair_asked.get() > 0))
            || (self.engine_after_lock && self.locked.get())
            || self
                .engine_after
                .is_some_and(|after| self.pauses.get() >= after)
    }

    fn supervisor_reachable(&self) -> bool {
        self.supervisor_up.get()
            || (!self.exits && self.started().iter().any(|name| name == "soyeht-ptyd"))
    }

    fn service_registration(&self) -> Registration {
        self.status_asked.set(self.status_asked.get() + 1);
        if !self.locked.get() {
            self.status_asked_without_lock.set(true);
        }
        match (self.stale, self.registered, self.partial) {
            (true, _, _) => Registration::Stale,
            (_, true, _) => Registration::Full,
            (_, _, true) => Registration::Partial,
            _ => Registration::None,
        }
    }

    fn start_service(&self) -> bool {
        self.service_asked.set(self.service_asked.get() + 1);
        !self.service_refuses
    }

    fn repair_service(&self) -> bool {
        self.repair_asked.set(self.repair_asked.get() + 1);
        !self.repair_fails
    }

    fn program_exists(&self, path: &Path) -> bool {
        !self.missing.iter().any(|name| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(name)
        })
    }

    fn lock(&self) -> io::Result<Option<Box<dyn Any>>> {
        self.locked.set(true);
        let freed = self
            .lock_freed_after
            .is_some_and(|after| self.pauses.get() >= after);
        match if freed { Lock::Free } else { self.lock } {
            Lock::Free => Ok(Some(Box::new(()))),
            Lock::Held => Ok(None),
            Lock::Broken => Err(io::ErrorKind::PermissionDenied.into()),
        }
    }

    fn prepare_logs(&self) -> io::Result<()> {
        if self.logs_fail {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    fn start(
        &self,
        program: &Path,
        _log_name: &str,
        restart_supervisor: Option<&Path>,
    ) -> io::Result<Box<dyn Started>> {
        if self.spawn_fails {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let name = program.file_name().unwrap().to_string_lossy();
        self.started
            .borrow_mut()
            .push(name.trim_end_matches(EXE_SUFFIX).to_owned());
        self.restart
            .borrow_mut()
            .push(restart_supervisor.map(Path::to_owned));
        Ok(Box::new(Child(self.exits)))
    }

    fn pause(&self) -> bool {
        self.pauses.set(self.pauses.get() + 1);
        self.stop_after
            .is_none_or(|after| self.pauses.get() < after)
    }

    fn clear_newer_data_note(&self) {
        self.note_present.set(false);
    }

    fn data_is_newer(&self) -> bool {
        self.note_present.get()
            || self
                .note_after
                .is_some_and(|after| self.pauses.get() >= after)
    }
}

/// A host whose services are registered to start at login.
fn registered() -> Fake {
    Fake {
        registered: true,
        ..Fake::new()
    }
}

/// The start succeeds and no program was started.
pub(super) fn ensured_without_starting(host: &Fake) {
    assert_eq!(ensure(&plan(), host), Ok(()));
    assert!(host.started().is_empty());
}

pub(super) fn plan() -> Plan {
    Plan {
        directory: PathBuf::from("/data"),
        programs: Some(PathBuf::from("/app")),
    }
}

#[test]
fn an_engine_that_answers_is_left_alone() {
    let host = Fake {
        engine_up: Cell::new(true),
        missing: vec!["soyeht-engine", "soyeht-ptyd"],
        ..Fake::new()
    };
    ensured_without_starting(&host);
    assert!(!host.locked.get());
}

#[test]
fn the_supervisor_then_the_engine_are_started_and_waited_for() {
    let host = Fake {
        engine_after: Some(3),
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &host), Ok(()));
    assert_eq!(host.started(), ["soyeht-ptyd", "soyeht-engine"]);
    assert_eq!(host.service_asked.get(), 0, "no service is registered");
}

#[test]
fn nothing_is_started_after_an_uninstall_ended_the_programs() {
    let host = Fake {
        uninstalled: true,
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &host), Err(StartError::Uninstalled));
    assert!(host.started().is_empty());
    assert!(!host.locked.get());
}

#[test]
fn an_engine_that_answers_is_left_alone_even_after_an_uninstall_was_seen() {
    let host = Fake {
        uninstalled: true,
        engine_up: Cell::new(true),
        ..Fake::new()
    };
    ensured_without_starting(&host);
}

#[test]
fn a_registered_service_is_asked_to_start_and_no_program_is_started() {
    let host = Fake {
        engine_after_service: true,
        // The window's folder holds nothing: a service has its own programs.
        missing: vec!["soyeht-engine", "soyeht-ptyd"],
        ..registered()
    };
    ensured_without_starting(&host);
    assert_eq!(host.service_asked.get(), 1);
}

#[test]
fn a_service_that_was_started_and_does_not_bring_the_engine_up_is_not_replaced_by_one_of_ours() {
    let host = registered();
    assert_eq!(ensure(&plan(), &host), Err(StartError::TimedOut));
    assert_eq!(host.service_asked.get(), 1);
    // An engine of ours beside the service would make the service fail on the lock for ever.
    assert!(host.started().is_empty());
}

#[test]
fn a_service_manager_that_refuses_leaves_the_window_to_start_its_own_programs() {
    let host = Fake {
        service_refuses: true,
        engine_after: Some(3),
        ..registered()
    };
    assert_eq!(ensure(&plan(), &host), Ok(()));
    assert_eq!(host.service_asked.get(), 1);
    assert_eq!(host.started(), ["soyeht-ptyd", "soyeht-engine"]);
}

#[test]
fn a_refused_service_and_no_programs_beside_the_window_is_the_missing_program() {
    let host = Fake {
        service_refuses: true,
        missing: vec!["soyeht-engine"],
        ..registered()
    };
    assert_eq!(
        ensure(&plan(), &host),
        Err(StartError::MissingProgram("soyeht-engine"))
    );
    assert_eq!(host.service_asked.get(), 1);
}

#[test]
fn an_engine_that_answers_is_not_started_again_by_a_service_or_a_program() {
    let host = Fake {
        engine_up: Cell::new(true),
        ..registered()
    };
    ensured_without_starting(&host);
    assert_eq!(host.service_asked.get(), 0);
}

#[test]
fn an_uninstall_stops_a_registered_service_from_being_asked() {
    let host = Fake {
        uninstalled: true,
        ..registered()
    };
    assert_eq!(ensure(&plan(), &host), Err(StartError::Uninstalled));
    assert_eq!(host.service_asked.get(), 0);
    assert!(host.started().is_empty());
}

#[test]
fn a_window_that_loses_the_race_waits_and_asks_no_service() {
    let host = Fake {
        lock: Lock::Held,
        engine_after: Some(2),
        ..registered()
    };
    ensured_without_starting(&host);
    assert_eq!(host.service_asked.get(), 0);
}

#[test]
fn a_service_started_while_the_window_waited_for_the_lock_is_not_asked_again() {
    let host = Fake {
        engine_after_lock: true,
        ..registered()
    };
    ensured_without_starting(&host);
    assert_eq!(host.service_asked.get(), 0);
}

#[test]
fn a_window_stopped_while_the_service_starts_ends_the_wait() {
    let host = Fake {
        stop_after: Some(2),
        ..registered()
    };
    assert_eq!(ensure(&plan(), &host), Err(StartError::Stopped));
}

#[test]
fn the_service_manager_is_asked_only_by_the_window_that_holds_the_start_lock() {
    let winner = Fake {
        engine_after: Some(3),
        ..registered()
    };
    assert_eq!(ensure(&plan(), &winner), Ok(()));
    assert_eq!(winner.status_asked.get(), 1);
    assert!(
        !winner.status_asked_without_lock.get(),
        "`service status` can take a minute: it is asked under the lock"
    );
    let loser = Fake {
        lock: Lock::Held,
        engine_after: Some(3),
        ..registered()
    };
    ensured_without_starting(&loser);
    assert_eq!(loser.status_asked.get(), 0);
    let engine_up = Fake {
        engine_up: Cell::new(true),
        ..registered()
    };
    ensured_without_starting(&engine_up);
    assert_eq!(engine_up.status_asked.get(), 0);
}

#[test]
fn a_window_that_loses_the_race_waits_at_most_as_long_as_the_winner_can_hold_the_lock() {
    let host = Fake {
        lock: Lock::Held,
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &host), Err(StartError::TimedOut));
    assert_eq!(host.pauses.get(), FOLLOWER_POLLS);
    // `service status` and a refused `service start`, each within the policy's deadline, then
    // the two waits of the winner's own start.
    let winner_worst = 2 * SERVICE_COMMAND_MS + 2 * u64::from(POLLS) * POLL_MS;
    assert!(u64::from(FOLLOWER_POLLS) * POLL_MS >= winner_worst);
}

#[test]
fn a_window_that_loses_the_race_takes_the_lock_the_moment_the_winner_fails_and_leaves() {
    // The winner's start failed early and it let go: the loser decides for itself at once, here
    // by starting the programs, not after the cap.
    let host = Fake {
        lock: Lock::Held,
        lock_freed_after: Some(3),
        engine_after: Some(10),
        ..Fake::new()
    };
    let outcome = ensure(&plan(), &host);
    let (started, pauses) = (host.started(), host.pauses.get());
    assert_eq!(outcome, Ok(()));
    assert_eq!(started.len(), 2, "{started:?}");
    assert!(pauses < 20, "{pauses} pauses");
}

#[test]
fn a_loser_whose_winner_failed_on_a_partial_registration_says_so_at_once() {
    let host = Fake {
        lock: Lock::Held,
        lock_freed_after: Some(2),
        partial: true,
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &host), Err(StartError::PartialService));
    assert_eq!(host.pauses.get(), 2);
}

#[test]
fn part_of_a_registration_starts_nothing_and_says_how_to_repair_it() {
    let host = Fake {
        partial: true,
        ..Fake::new()
    };
    let error = ensure(&plan(), &host).unwrap_err();
    assert_eq!(error, StartError::PartialService);
    assert!(error.to_string().contains("Start Soyeht at login"));
    assert_eq!(host.service_asked.get(), 0);
    assert!(host.started().is_empty());
}

/// A data folder with an engine's lock file in it, which is what a window that had an engine
/// finds there until the data is deleted.
fn data_folder(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("next-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(fs::ENGINE_LOCK), "1").unwrap();
    directory
}

fn watching(directory: &Path) -> Watch {
    Watch::begin(&Autostart::in_directory(directory.to_owned(), None))
}

#[test]
fn an_uninstall_is_a_record_that_is_new_or_changed_since_the_window_began() {
    let directory = data_folder("record");
    let watch = watching(&directory);
    assert!(!watch.uninstalled());
    // New since the window began.
    fs::mark_uninstalled(&directory).unwrap();
    assert!(watch.uninstalled());
    // A window that begins now is a new start: it takes the record as it finds it.
    let later = watching(&directory);
    assert!(!later.uninstalled());
    // Another uninstall, with the same record left in the folder, is a change.
    fs::mark_uninstalled(&directory).unwrap();
    assert!(later.uninstalled());
    // Taken away, there is nothing to take for an uninstall.
    fs::clear_uninstalled(&directory).unwrap();
    assert!(!watch.uninstalled());
    assert!(!later.uninstalled());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_record_the_person_left_by_turning_the_login_start_off_is_taken_as_the_baseline() {
    // Turning the setting off in this window runs `service uninstall`, which leaves a record.
    let directory = data_folder("own");
    let mut watch = watching(&directory);
    fs::mark_uninstalled(&directory).unwrap();
    watch.accept_current();
    let after_its_own = watch.uninstalled();
    // An uninstall by someone else after that still stops the window.
    fs::mark_uninstalled(&directory).unwrap();
    let after_another = watch.uninstalled();
    std::fs::remove_dir_all(&directory).unwrap();
    assert_eq!((after_its_own, after_another), (false, true));
}

#[test]
fn a_record_that_was_there_before_the_window_is_not_an_uninstall() {
    // A restored backup, a clock that went back, an old uninstall that left its record: the
    // window starts its engine.
    let directory = data_folder("before");
    fs::mark_uninstalled(&directory).unwrap();
    let watch = watching(&directory);
    assert!(!watch.uninstalled());
    // Nothing takes the record away: it is the baseline, and an uninstall that writes it again
    // is a change.
    assert!(fs::uninstall_record(&directory).unwrap().is_some());
    fs::mark_uninstalled(&directory).unwrap();
    assert!(watch.uninstalled());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn deleted_data_is_an_uninstall_only_for_a_window_that_had_an_engine() {
    let directory = data_folder("deleted");
    let mut watch = watching(&directory);
    std::fs::remove_file(directory.join(fs::ENGINE_LOCK)).unwrap();
    // A first run has no lock file yet.
    assert!(!watch.uninstalled());
    watch.engine_answered();
    assert!(watch.uninstalled());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_looked_into_is_not_deleted_data() {
    use std::os::unix::fs::PermissionsExt;
    let directory = data_folder("denied");
    let mut watch = watching(&directory);
    watch.engine_answered();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Whether the lock file is there cannot be told, and that is not "gone". (A privileged
    // account can look anyway, and then it is there.)
    assert!(!watch.uninstalled());
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
}

/// What each program started was told to restart, when the engine starts after `host` is set up.
fn restart_told(supervisor_up: bool, missing: Vec<&'static str>) -> Vec<Option<PathBuf>> {
    let host = Fake {
        supervisor_up: Cell::new(supervisor_up),
        missing,
        engine_after: Some(3),
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &host), Ok(()));
    host.restart.borrow().clone()
}

#[test]
fn the_engine_is_told_how_to_start_the_supervisor_again_and_the_supervisor_is_not() {
    let supervisor = Some(PathBuf::from("/app").join(format!("soyeht-ptyd{EXE_SUFFIX}")));
    assert_eq!(restart_told(false, vec![]), [None, supervisor.clone()]);
    // A supervisor that answers is still the one the engine may start again later.
    assert_eq!(restart_told(true, vec![]), [supervisor]);
    // Without the program next to the window there is nothing to tell the engine.
    assert_eq!(restart_told(true, vec!["soyeht-ptyd"]), [None]);
}

#[test]
fn a_running_supervisor_is_not_started_again_and_needs_no_program_of_its_own() {
    for missing in [vec![], vec!["soyeht-ptyd"]] {
        let host = Fake {
            supervisor_up: Cell::new(true),
            missing,
            engine_after: Some(1),
            ..Fake::new()
        };
        assert_eq!(ensure(&plan(), &host), Ok(()));
        assert_eq!(host.started(), ["soyeht-engine"]);
    }
}

#[test]
fn a_missing_program_is_named_and_nothing_is_started() {
    for missing in ["soyeht-engine", "soyeht-ptyd"] {
        let host = Fake {
            missing: vec![missing],
            ..Fake::new()
        };
        assert_eq!(
            ensure(&plan(), &host),
            Err(StartError::MissingProgram(missing))
        );
        assert!(host.started().is_empty());
    }
}

#[test]
fn a_logs_folder_that_cannot_be_made_is_a_directory_error_and_nothing_is_started() {
    let host = Fake {
        logs_fail: true,
        ..Fake::new()
    };
    assert_eq!(
        ensure(&plan(), &host),
        Err(StartError::Directory(io::ErrorKind::PermissionDenied))
    );
    assert!(host.started().is_empty());
}

#[test]
fn an_unknown_program_folder_is_a_missing_program() {
    let plan = Plan {
        programs: None,
        ..plan()
    };
    assert_eq!(
        ensure(&plan, &Fake::new()),
        Err(StartError::MissingProgram("soyeht-engine"))
    );
}

#[test]
fn a_window_that_loses_the_race_waits_for_the_other_and_starts_nothing() {
    let host = Fake {
        lock: Lock::Held,
        engine_after: Some(5),
        ..Fake::new()
    };
    ensured_without_starting(&host);
    assert_eq!(host.pauses.get(), 5);
}

#[test]
fn an_engine_that_came_up_while_the_lock_was_taken_is_not_started_again() {
    let host = Fake {
        engine_after_lock: true,
        ..Fake::new()
    };
    ensured_without_starting(&host);
}

#[test]
fn a_start_that_cannot_be_made_is_an_error_of_its_kind() {
    let spawn = Fake {
        spawn_fails: true,
        ..Fake::new()
    };
    assert_eq!(
        ensure(&plan(), &spawn),
        Err(StartError::Spawn(
            "soyeht-ptyd",
            io::ErrorKind::PermissionDenied
        ))
    );
    let lock = Fake {
        lock: Lock::Broken,
        ..Fake::new()
    };
    assert_eq!(
        ensure(&plan(), &lock),
        Err(StartError::Lock(io::ErrorKind::PermissionDenied))
    );
}

#[test]
fn a_program_that_ends_at_once_is_told_by_name() {
    let supervisor = Fake {
        exits: true,
        ..Fake::new()
    };
    assert_eq!(
        ensure(&plan(), &supervisor),
        Err(StartError::Exited("soyeht-ptyd"))
    );
    let engine = Fake {
        exits: true,
        supervisor_up: Cell::new(true),
        ..Fake::new()
    };
    assert_eq!(
        ensure(&plan(), &engine),
        Err(StartError::Exited("soyeht-engine"))
    );
}

#[test]
fn an_engine_that_never_answers_times_out_and_a_stopped_application_ends_the_wait() {
    let silent = Fake {
        supervisor_up: Cell::new(true),
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &silent), Err(StartError::TimedOut));
    assert_eq!(silent.pauses.get(), POLLS);
    let stopped = Fake {
        supervisor_up: Cell::new(true),
        stop_after: Some(2),
        ..Fake::new()
    };
    assert_eq!(ensure(&plan(), &stopped), Err(StartError::Stopped));
}

/// The data directory of the Dev profile below a fixed base, as the profile module finds it.
fn data() -> crate::Result<PathBuf> {
    soyeht_protocol::data_directory::data_directory(
        &soyeht_protocol::profile::DEV,
        Some("/data".into()),
    )
    .map_err(crate::Error::from)
}

#[test]
fn an_environment_socket_turns_the_start_off() {
    let exe = || Ok(PathBuf::from("/app/soyeht-desktop"));
    assert_eq!(
        Autostart::from_parts(Some("/run/x.sock".into()), data(), exe()),
        Autostart::Off
    );
    // An empty value is the same as none, as for the socket itself.
    let on = Autostart::from_parts(Some(OsString::new()), data(), exe());
    assert!(matches!(on, Autostart::On(_)));
    assert_eq!(on, Autostart::from_parts(None, data(), exe()));
}

#[test]
fn the_plan_uses_the_profile_directory_and_the_folder_of_the_executable() {
    let on = Autostart::from_parts(None, data(), Ok(PathBuf::from("/app/soyeht-desktop")));
    let Autostart::On(plan) = &on else {
        panic!("expected a start");
    };
    assert_eq!(plan.programs, Some(PathBuf::from("/app")));
    assert_eq!(plan.directory, data().unwrap());
    let unknown = Autostart::from_parts(None, data(), Err(io::ErrorKind::NotFound.into()));
    assert!(matches!(
        unknown,
        Autostart::On(Plan { programs: None, .. })
    ));
    let no_base =
        soyeht_protocol::data_directory::data_directory(&soyeht_protocol::profile::DEV, None)
            .map_err(crate::Error::from);
    assert_eq!(
        Autostart::from_parts(None, no_base, Ok("/app/x".into())),
        Autostart::Off
    );
}

#[test]
fn the_log_keeps_the_kind_and_the_message_names_no_path() {
    use log::Failure as _;
    let error = StartError::Spawn("soyeht-engine", io::ErrorKind::PermissionDenied);
    assert_eq!(error.failure_kind(), "spawn.PermissionDenied");
    assert_eq!(StartError::TimedOut.failure_kind(), "timed_out");
    // A window that only waited for another window's start must not claim to have started one.
    assert!(!StartError::TimedOut.to_string().contains("started"));
    for error in [
        StartError::MissingProgram("soyeht-engine"),
        StartError::Exited("soyeht-ptyd"),
        StartError::Directory(io::ErrorKind::NotFound),
        StartError::DataIsNewer,
        error,
    ] {
        assert!(!error.to_string().contains('/'), "{error}");
    }
    assert_eq!(StartError::DataIsNewer.failure_kind(), "data_is_newer");
    assert_eq!(
        StartError::DataIsNewer.to_string(),
        "This Soyeht is older than the data on this computer. \
         Install the latest version to open it. Your data was not changed."
    );
}

#[test]
fn newer_data_note_ends_service_and_detached_waits_and_stale_or_live_engine_wins() {
    let mut service = registered();
    service.note_after = Some(2);
    assert_eq!(ensure(&plan(), &service), Err(StartError::DataIsNewer));
    assert_eq!(service.pauses.get(), 2);
    assert!(service.started().is_empty());
    let mut detached = Fake::new();
    detached.supervisor_up.set(true);
    detached.exits = true;
    detached.note_after = Some(0);
    assert_eq!(ensure(&plan(), &detached), Err(StartError::DataIsNewer));
    assert_eq!(detached.pauses.get(), 0);
    let mut stale = Fake::new();
    stale.note_present.set(true);
    stale.engine_after = Some(2);
    assert_eq!(ensure(&plan(), &stale), Ok(()));
    let mut stale_service = registered();
    stale_service.note_present.set(true);
    stale_service.engine_after_service = true;
    ensured_without_starting(&stale_service);
    let mut engine_wins = registered();
    engine_wins.engine_after = Some(2);
    engine_wins.note_after = Some(2);
    ensured_without_starting(&engine_wins);
}

#[test]
fn a_follower_stops_when_uninstalled_while_waiting_or_after_taking_the_lock() {
    for lock_freed_after in [None, Some(2)] {
        let host = Fake {
            lock: Lock::Held,
            lock_freed_after,
            uninstalled_after: Some(2),
            ..Fake::new()
        };
        let ended = ensure(&plan(), &host);
        assert_eq!(ended, Err(StartError::Uninstalled));
        assert_eq!((host.started().len(), host.pauses.get()), (0, 2));
    }
}
