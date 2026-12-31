use super::*;
use soyeht_protocol::{
    client_policy::SAVED_MACHINES_FILE, data_directory::data_directory,
    profile::PAIRED_CREDENTIAL_SERVICE,
};
use soyeht_service::{CommandOutput, System};
use std::{cell::RefCell, fs};

/// A service manager that says yes to everything and remembers what it was asked. It runs
/// nothing: `defaults` and `security` would reach the real account whatever the home folder.
#[derive(Default)]
pub(super) struct Yes {
    pub(super) asked: RefCell<Vec<String>>,
    /// The home folder the user database names for the account.
    pub(super) account: Option<PathBuf>,
    /// The Keychain refuses, instead of having no key.
    pub(super) locked: bool,
    /// The bundle identifier every `Info.plist` names.
    pub(super) bundle_id: String,
    /// The system refuses to move the app to the Trash.
    pub(super) trash_fails: bool,
    /// The programs that fail, as `systemctl` does with no user bus.
    pub(super) down: &'static [&'static str],
    /// The processes asked to end and the folders whose power settings were put back: a rig
    /// ends nothing and changes no setting.
    pub(super) reached: RefCell<Vec<String>>,
    /// The mark of an open window, which the person closes while the run waits for it.
    pub(super) window: RefCell<Option<fs::File>>,
    /// The temporary folders: none, so that a rig never looks into the machine's own.
    pub(super) temporary: Vec<PathBuf>,
    /// The power helper's folders: none unless a test makes some, never the machine's own.
    pub(super) helper_folders: Vec<PathBuf>,
}

impl Commands for Yes {
    fn run(&self, program: &str, arguments: &[&str]) -> soyeht_service::Result<CommandOutput> {
        self.asked
            .borrow_mut()
            .push(format!("{program} {}", arguments.join(" ")));
        // The Keychain of this rig holds no key, which `security` says by its exit status.
        let keychain = program.ends_with("security");
        let refused =
            self.down.contains(&program) || (self.trash_fails && program.ends_with("trash"));
        Ok(CommandOutput {
            success: !keychain && !refused,
            code: Some(match (keychain, self.locked) {
                (false, _) => i32::from(refused),
                (true, false) => 44,
                (true, true) => 36,
            }),
            stdout: if program.ends_with("plutil") {
                format!("{}\n", self.bundle_id)
            } else {
                String::new()
            },
            ..CommandOutput::default()
        })
    }

    fn account_home(&self) -> io::Result<Option<PathBuf>> {
        Ok(self.account.clone())
    }

    fn terminate(&self, pid: u32) -> io::Result<()> {
        self.reached.borrow_mut().push(format!("terminate {pid}"));
        Ok(())
    }

    fn put_power_back(&self, data: &Path) {
        self.reached
            .borrow_mut()
            .push(format!("power {}", data.display()));
    }

    fn temporary_folders(&self) -> Vec<PathBuf> {
        self.temporary.clone()
    }

    fn power_helper_folders(&self, _label: &str) -> Vec<PathBuf> {
        self.helper_folders.clone()
    }

    fn pause(&self, duration: Duration) {
        if duration.as_secs() == 1 {
            drop(self.window.borrow_mut().take());
        }
        self.reached
            .borrow_mut()
            .push(format!("pause {}", duration.as_secs()));
    }
}

pub(super) struct Rig {
    pub(super) root: PathBuf,
    pub(super) layout: Layout,
}

impl Rig {
    pub(super) fn new(label: &str) -> Self {
        // Short enough for the path of a Unix socket, which the temporary folder of macOS is not.
        let parent = if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let root = parent.join(format!("next-uninstall-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let layout = Layout {
            system: System::current(),
            profile: &soyeht_protocol::profile::PROD,
            data: data_directory(&soyeht_protocol::profile::PROD, Some(root.join("base"))).unwrap(),
            home: root.join("home"),
            config_home: None,
            user_id: "501".into(),
            user_name: None,
        };
        fs::create_dir_all(layout.data.join("logs")).unwrap();
        fs::write(layout.data.join("soyeht.db"), "rows").unwrap();
        fs::create_dir_all(&layout.home).unwrap();
        Self { root, layout }
    }
}

impl Rig {
    fn run(
        &self,
        commands: &Yes,
        options: &Options,
        ask: impl FnOnce(&Layout) -> Result<String>,
    ) -> Result<Value> {
        uninstall(
            &self.layout,
            commands,
            options,
            (&self.root.join("base"), Duration::ZERO),
            ask,
        )
        .map_err(Failure::into_error)
    }
}

impl Rig {
    /// The message of a run that must be refused.
    fn refusal(&self, commands: &Yes, options: &Options) -> String {
        self.run(commands, options, no_question)
            .unwrap_err()
            .to_string()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[cfg(unix)]
impl Rig {
    /// An engine that keeps answering on the rig's socket while the listener lives.
    pub(super) fn engine_answers(&self) -> std::os::unix::net::UnixListener {
        let socket = self
            .layout
            .data
            .join(soyeht_protocol::profile::ENGINE_SOCKET);
        std::os::unix::net::UnixListener::bind(socket).unwrap()
    }
}

fn no_question(_: &Layout) -> Result<String> {
    Err(invalid("asked a question"))
}

#[test]
fn an_open_window_refuses_a_typed_uninstall_before_anything_is_touched() {
    let rig = Rig::new("openwindow");
    let commands = Yes::default();
    let window = soyeht_platform::fs::announce_window(&window_marks(&rig.layout), 7).unwrap();
    for options in [Options::default(), DELETE_YES] {
        let message = rig.refusal(&commands, &options);
        assert_eq!(message, format!("{UNINSTALL_OTHER_WINDOW} 7"));
    }
    assert!(commands.asked.borrow().is_empty());
    assert!(rig.layout.data.join("soyeht.db").is_file());
    drop(window);
}

#[test]
fn the_options_are_two_flags_and_yes_needs_delete_data() {
    assert_eq!(parse(&[]).unwrap(), Options::default());
    assert_eq!(parse(&["--delete-data", "--yes"]).unwrap(), DELETE_YES);
    assert!(parse(&["--yes"]).is_err());
    assert!(parse(&["--purge"]).is_err());
}

#[test]
fn a_detached_run_needs_a_window_and_asks_no_question() {
    assert_eq!(
        parse(&["--remove-app", "--detach", "--after", "42"]).unwrap(),
        Options {
            remove_app: true,
            detach: true,
            after: Some(42),
            ..Options::default()
        }
    );
    for refused in [
        &["--detach"][..],
        &["--after"],
        &["--after", "me"],
        &["--delete-data", "--after", "42"],
        &["--delete-projects"],
        &["--list-projects", "--delete-data"],
        &["--list-windows", "--delete-data"],
        &["--list-projects", "--list-windows"],
    ] {
        assert!(parse(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn the_log_of_a_handed_over_run_goes_with_the_process_it_follows() {
    let parsed = parse(&["--after", "42", "--log", "/state/prod-42.log"]).unwrap();
    assert_eq!(parsed.log, Some(PathBuf::from("/state/prod-42.log")));
    // A name is the value of its option whatever it looks like.
    let parsed = parse(&[
        "--after",
        "42",
        "--saved-machine",
        "a b",
        "--saved-machine",
        "--remove-app",
        "--saved-more",
        "2",
    ])
    .unwrap();
    assert_eq!(parsed.saved_machines, ["a b", "--remove-app"]);
    assert!(!parsed.remove_app && parsed.saved_more == 2);
    for refused in [
        &["--log", "/state/a.log"][..],
        &["--after", "42", "--log"],
        &["--saved-machine", "a"],
        &["--after", "42", "--saved-machine"],
        &["--saved-more", "1"],
        &["--after", "42", "--saved-more", "many"],
    ] {
        assert!(parse(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn only_the_profile_name_confirms() {
    assert!(confirms("prod\n", "prod"));
    assert!(confirms("  prod ", "prod"));
    for answer in ["", "y", "yes", "dev", "PROD", "prod prod"] {
        assert!(!confirms(answer, "prod"), "{answer:?}");
    }
}

const DELETE: Options = delete(false);
const DELETE_YES: Options = delete(true);

const fn delete(yes: bool) -> Options {
    Options {
        delete_data: true,
        delete_projects: false,
        list_projects: false,
        list_windows: false,
        yes,
        remove_app: false,
        detach: false,
        after: None,
        log: None,
        saved_machines: Vec::new(),
        saved_more: 0,
    }
}

#[test]
fn the_default_unregisters_both_services_and_keeps_the_data() {
    let rig = Rig::new("keep");
    let commands = Yes::default();
    let result = rig
        .run(&commands, &Options::default(), no_question)
        .unwrap();
    assert_eq!(result["dataDeleted"], json!(false));
    assert_eq!(result["services"].as_array().unwrap().len(), 2);
    assert!(rig.layout.data.join("soyeht.db").is_file());
    // Both services are this profile's own, and no legacy name was asked about. A systemd
    // manager with no unit file asks only for a reload, so the names come from the report.
    for service in result["services"].as_array().unwrap() {
        let name = service["name"].as_str().unwrap().to_lowercase();
        assert!(name.contains("next"), "{name}");
    }
    let asked = commands.asked.borrow().join("\n");
    for legacy in soyeht_protocol::legacy::BUNDLE_IDS {
        assert!(!asked.contains(legacy), "{asked}");
    }
}

/// `--delete-data` confirmed with the profile's name, which deletes the data.
fn confirmed_delete(rig: &Rig, commands: &Yes) -> serde_json::Value {
    let result = rig.run(commands, &DELETE, |_| Ok("prod\n".into())).unwrap();
    assert_eq!(result["dataDeleted"], json!(true));
    result
}

/// A rig of a Linux with one unit file and no user service manager to reach, and that file.
pub(super) fn linux_with_no_manager(label: &str) -> (Rig, Yes, PathBuf) {
    let mut rig = Rig::new(label);
    rig.layout.system = System::Linux;
    let units = rig.layout.home.join(".config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    let unit = units.join(soyeht_protocol::profile::PROD.ptyd_systemd_unit);
    fs::write(&unit, "[Unit]\n").unwrap();
    let commands = Yes {
        down: &["systemctl"],
        ..Yes::default()
    };
    (rig, commands, unit)
}

/// Outside a Soyeht terminal a manager that cannot be reached stops nothing, `--delete-data`
/// included.
#[test]
fn with_no_service_manager_the_units_are_removed_and_the_data_goes() {
    let (rig, commands, unit) = linux_with_no_manager("no-manager");
    let result = confirmed_delete(&rig, &commands);
    let warning = result["warning"].as_str().unwrap();
    assert!(warning.contains("drops the units"), "{warning}");
    assert!(!unit.exists() && !rig.layout.data.exists());
}

#[test]
fn delete_data_asks_first_and_a_wrong_answer_changes_nothing() {
    let rig = Rig::new("refuse");
    let commands = Yes::default();
    let error = rig
        .run(&commands, &DELETE, |_| Ok("yes\n".into()))
        .unwrap_err()
        .to_string();
    assert!(error.contains("nothing was changed"), "{error}");
    assert!(commands.asked.borrow().is_empty(), "no service was touched");
    assert!(rig.layout.data.join("soyeht.db").is_file());
}

#[test]
fn delete_data_with_the_profile_name_removes_the_data_after_the_services() {
    let rig = Rig::new("delete");
    let commands = Yes::default();
    confirmed_delete(&rig, &commands);
    assert!(!rig.layout.data.exists());
    assert!(!commands.asked.borrow().is_empty());
}

/// Saves the machines of the shared vector in the rig's data, as the window of `form` writes them.
pub(super) fn save_machines(rig: &Rig, form: &str) {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../../contracts/vectors/saved-machines.json"
    ))
    .unwrap();
    fs::create_dir_all(&rig.layout.data).unwrap();
    let file = rig.layout.data.join(SAVED_MACHINES_FILE);
    fs::write(file, serde_json::to_vec(&vectors[form]).unwrap()).unwrap();
}

/// The paired access this computer keeps goes with its data: on a Mac from the Keychain, the
/// whole service when no other profile has data and only its own items while one has; elsewhere
/// with the file it is in. The report names the machines that still list this computer.
#[test]
fn delete_data_forgets_the_paired_machines_and_names_the_ones_that_still_list_this_computer() {
    let mut rig = Rig::new("paired");
    for (system, form) in [(System::Linux, "desktop"), (System::Windows, "desktop")] {
        rig.layout.system = system;
        save_machines(&rig, form);
        let commands = Yes::default();
        let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
        assert_eq!(result[STILL_LISTED], json!(["studio", "nas"]));
        assert!(!rig.layout.data.join(SAVED_MACHINES_FILE).exists());
        assert!(!commands.asked.borrow().join("\n").contains("security"));
    }

    rig.layout.system = System::Macos;
    let mac = || Yes {
        account: Some(rig.layout.home.clone()),
        ..Yes::default()
    };
    let service = format!("delete-generic-password -s {PAIRED_CREDENTIAL_SERVICE}");
    let items = |commands: &Yes| -> Vec<String> {
        let asked = commands.asked.borrow();
        let of_the_service = asked.iter().filter(|call| call.contains(&service));
        of_the_service
            .map(|call| {
                let after = call.split(&service).nth(1).unwrap_or_default();
                let named = after.trim().strip_prefix("-a ").unwrap_or_default();
                named.split(' ').next().unwrap_or_default().to_owned()
            })
            .collect()
    };
    // Kept data keeps the access with it, and nothing is said.
    save_machines(&rig, "mac");
    let commands = mac();
    let result = rig
        .run(&commands, &Options::default(), no_question)
        .unwrap();
    assert!(result.get(STILL_LISTED).is_none() && items(&commands).is_empty());
    // The last profile with data: the service is emptied, so no item is named.
    let commands = mac();
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert_eq!(result[STILL_LISTED], json!(["studio", "nas"]));
    assert_eq!(items(&commands), [""]);
    // Dev has data: only this profile's two items go.
    let dev = data_directory(&soyeht_protocol::profile::DEV, Some(rig.root.join("base")));
    fs::create_dir_all(dev.unwrap().join("logs")).unwrap();
    save_machines(&rig, "mac");
    let commands = mac();
    rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert_eq!(items(&commands), ["paired-machine-A1", "paired-machine-C3"]);

    // A file that cannot be read is said, after everything else went.
    fs::create_dir_all(&rig.layout.data).unwrap();
    fs::write(rig.layout.data.join(SAVED_MACHINES_FILE), "{not json").unwrap();
    let commands = mac();
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    let left = result[LEFT_BEHIND].to_string();
    // Dev has data, so which Keychain items are this profile's cannot be known: they are said.
    assert!(
        left.contains("saved machines") && left.contains("in the Keychain: left there"),
        "{result}"
    );
    assert!(items(&commands).is_empty());
    assert!(!rig.layout.data.join(SAVED_MACHINES_FILE).exists());
}

/// The settings file of the Mac app of `rig`'s profile, written.
fn app_settings(rig: &Rig) -> PathBuf {
    let preferences = rig.layout.home.join("Library/Preferences");
    fs::create_dir_all(&preferences).unwrap();
    let settings = preferences.join(format!("{}.plist", rig.layout.profile.macos_app_id));
    fs::write(&settings, "settings").unwrap();
    settings
}

#[test]
fn delete_data_also_removes_what_the_mac_app_keeps_outside_the_data() {
    let mut rig = Rig::new("appdata");
    rig.layout.system = System::Macos;
    let settings = app_settings(&rig);
    let account = Some(rig.layout.home.clone());
    let commands = Yes {
        account: account.clone(),
        ..Yes::default()
    };
    rig.run(&commands, &Options::default(), no_question)
        .unwrap();
    assert!(settings.is_file(), "a plain uninstall keeps the settings");
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert!(!settings.exists());
    assert!(commands.asked.borrow().join("\n").contains("security"));
    assert!(result.get("skipped").is_none() && result.get(LEFT_BEHIND).is_none());

    // A Keychain that refuses is named in the report, which is still the whole report.
    let commands = Yes {
        account,
        locked: true,
        ..Yes::default()
    };
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert!(result[LEFT_BEHIND].to_string().contains("Keychain"));
    assert_eq!(result["services"].as_array().unwrap().len(), 2);

    // A home that is not the account's reaches neither tool, and the report says so.
    let commands = Yes {
        account: Some(rig.root.join("account")),
        ..Yes::default()
    };
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    let asked = commands.asked.borrow().join("\n");
    assert!(
        !asked.contains("security") && !asked.contains("defaults"),
        "{asked}"
    );
    assert!(result["skipped"].to_string().contains("not the account's"));
}

#[test]
fn the_warning_says_what_happens_to_the_projects_and_on_the_mac_to_the_apps_own_data() {
    let mut rig = Rig::new("warning");
    for (system, mac) in [
        (System::Macos, true),
        (System::Linux, false),
        (System::Windows, false),
    ] {
        rig.layout.system = system;
        let text = warning(&rig.layout, "prod", "");
        assert!(!text.contains("project folders"), "{text}");
        assert_eq!(text.contains("voice provider keys"), mac, "{text}");
        assert!(text.ends_with("(prod) to confirm: "), "{text}");
    }
    let found = ProjectFolders {
        path: rig.layout.data.join("projects"),
        folders: 2,
    };
    let kept = projects_sentence(Some(&found), false);
    assert!(kept.contains("folders there: 2") && kept.contains("stay"));
    assert!(kept.contains(&found.path.display().to_string()), "{kept}");
    assert!(projects_sentence(Some(&found), true).contains("also deletes"));
    assert_eq!(projects_sentence(None, true), "");
}

#[test]
fn the_project_folders_stay_unless_asked_for_and_are_listed_without_changing_anything() {
    let rig = Rig::new("projects");
    let commands = Yes::default();
    assert_eq!(projects_of(&rig.layout).unwrap()["projects"], Value::Null);
    let projects = rig.layout.data.join("projects");
    fs::create_dir_all(projects.join("site")).unwrap();
    let listed = projects_of(&rig.layout).unwrap();
    assert_eq!(listed["projects"]["folders"], json!(1));
    assert_eq!(
        listed["projects"]["path"],
        json!(projects.display().to_string())
    );

    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert_eq!(
        result["projectsKept"],
        json!(projects.display().to_string())
    );
    assert!(projects.join("site").is_dir());
    assert!(!rig.layout.data.join("soyeht.db").exists());

    let all = Options {
        delete_projects: true,
        ..DELETE_YES
    };
    let result = rig.run(&commands, &all, no_question).unwrap();
    assert!(result.get("projectsKept").is_none());
    assert!(!rig.layout.data.exists());
}

#[test]
fn yes_deletes_without_asking() {
    let rig = Rig::new("yes");
    let result = rig.run(&Yes::default(), &DELETE_YES, no_question).unwrap();
    assert_eq!(result["dataDeleted"], json!(true));
    assert!(!rig.layout.data.exists());
}

#[test]
fn a_refused_deletion_leaves_the_services_registered_and_asks_nothing() {
    for name in ["nextcloud", "Documents/nextjs-app", "next-notes"] {
        let mut rig = Rig::new("guard");
        let place = rig.root.join("base").join(name);
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("mine"), "x").unwrap();
        rig.layout.data = place.clone();
        let commands = Yes::default();
        let error = rig.refusal(&commands, &DELETE_YES);
        assert!(error.contains("nothing was deleted"), "{name}: {error}");
        assert!(
            commands.asked.borrow().is_empty(),
            "{name}: a service was touched"
        );
        assert!(place.join("mine").is_file(), "{name}");
        // Nor does the prompt come first for a place that would be refused.
        let asked = rig
            .run(&commands, &DELETE, no_question)
            .unwrap_err()
            .to_string();
        assert!(!asked.contains("asked a question"), "{name}: {asked}");
    }
}

#[cfg(unix)]
#[test]
fn programs_that_do_not_stop_keep_the_data_and_the_message_says_what_happened() {
    let rig = Rig::new("running");
    let _engine = rig.engine_answers();
    let commands = Yes::default();
    let error = rig.refusal(&commands, &DELETE_YES);
    assert!(error.contains("services are unregistered"), "{error}");
    assert!(!error.contains("soyeht service stop"), "{error}");
    assert!(rig.layout.data.join("soyeht.db").is_file());
    assert!(
        !commands.asked.borrow().is_empty(),
        "the services were unregistered"
    );
}

#[test]
fn a_failed_keychain_removal_keeps_failed_machines_for_retry_without_half_deleting_data() {
    let mut rig = Rig::new("keychain-retry");
    rig.layout.system = System::Macos;
    let dev = data_directory(&soyeht_protocol::profile::DEV, Some(rig.root.join("base"))).unwrap();
    fs::create_dir_all(dev.join("logs")).unwrap();
    save_machines(&rig, "mac");

    let locked = Yes {
        account: Some(rig.layout.home.clone()),
        locked: true,
        ..Yes::default()
    };
    let first = rig.run(&locked, &DELETE_YES, no_question).unwrap();
    assert!(first[LEFT_BEHIND].to_string().contains("Keychain"));
    assert!(!rig.layout.data.join("soyeht.db").exists());
    let kept = machines::paired(&rig.layout.data).unwrap();
    assert_eq!(kept.len(), 2);
    assert!(!rig.layout.data.join(SAVED_MACHINES_FILE).exists());

    let unlocked = Yes {
        account: Some(rig.layout.home.clone()),
        ..Yes::default()
    };
    let second = rig.run(&unlocked, &DELETE_YES, no_question).unwrap();
    assert!(second.get(LEFT_BEHIND).is_none());
    let asked = unlocked.asked.borrow().join("\n");
    assert!(asked.contains("paired-machine-A1") && asked.contains("paired-machine-C3"));
    assert!(machines::paired(&rig.layout.data).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn mac_app_data_is_removed_when_data_dir_was_reached_through_a_symlink() {
    let mut rig = Rig::new("symlink-data");
    rig.layout.system = System::Macos;
    let alias = rig.root.join("alias-base");
    std::os::unix::fs::symlink(rig.root.join("base"), &alias).unwrap();
    rig.layout.data = data_directory(&soyeht_protocol::profile::PROD, Some(alias)).unwrap();
    let settings = app_settings(&rig);
    let commands = Yes {
        account: Some(rig.layout.home.clone()),
        ..Yes::default()
    };
    let result = rig.run(&commands, &DELETE_YES, no_question).unwrap();
    assert_eq!(result["dataDeleted"], json!(true));
    assert!(!settings.exists());
    assert!(commands.asked.borrow().join("\n").contains("security"));
}

#[test]
fn detached_start_refuses_when_stuck_in_a_windows_job_and_spawns_nothing() {
    let mut rig = Rig::new("detach-stuck");
    rig.layout.system = System::Windows;
    let executable = rig.root.join("soyeht.exe");
    fs::write(&executable, "program").unwrap();
    let options = Options {
        detach: true,
        after: Some(42),
        remove_app: true,
        ..Options::default()
    };
    let commands = Yes::default();
    let base = rig.root.join("base");
    let log = detached::log_file(&rig.root.join("logs"), "prod", 42);
    let error = start_detached(
        handover::Way::Stuck,
        &rig.layout,
        &commands,
        &options,
        (&base, &executable, &log),
        42,
        |_, _, _| panic!("must not spawn when stuck"),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("outside Soyeht"), "{error}");
    assert!(commands.asked.borrow().is_empty());
    assert!(rig.layout.data.join("soyeht.db").is_file());
}
