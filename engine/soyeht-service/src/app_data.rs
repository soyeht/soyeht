//! What the Mac app keeps outside the data directory, which `soyeht uninstall --delete-data`
//! removes too (ADR 0118): its preferences (the settings), the storage of its web panes (cookies,
//! local storage, caches), its saved window state, and the voice provider keys and the access to
//! paired machines it put in the Keychain. On Linux and Windows all of this is inside the data
//! directory, which goes with it.
//!
//! Every path is named after the profile's bundle identifier, below the person's `Library`, and
//! carries "next" ([`guard`]). The dictation models need nothing here: the app keeps them in the
//! data directory (ADR 0083). What an earlier build left in the downloader's shared cache folder
//! stays, since another application may use it.

use crate::{
    commands::Commands,
    data::FINDER_FILE,
    error::{Error, Result},
    guard,
    layout::Layout,
    system::System,
};
use soyeht_platform::fs::canonicalize;
use soyeht_protocol::{
    data_directory::{PROJECTS_DIRECTORY, data_directory},
    profile::{
        MAC_VOICE_KEY_SERVICE, PAIRED_CREDENTIAL_SERVICE, PAIRED_MACHINE_ACCOUNT_PREFIX, PROFILES,
    },
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The system's tools, by their full path: the person's `PATH` must not choose them.
const DEFAULTS: &str = "/usr/bin/defaults";
const SECURITY: &str = "/usr/bin/security";
/// More items than the apps can have saved in one service; past it the Keychain answers
/// something unexpected.
const MOST_ITEMS: usize = 64;
/// The exit status of `security` when no item matches (`errSecItemNotFound`). Its message is in
/// the person's language, so the status alone says it.
const NO_ITEM: i32 = 44;
/// The keychain the app saves into, below the account's home.
const LOGIN_KEYCHAIN: &str = "Library/Keychains/login.keychain-db";

/// What became of what the Mac app keeps outside the data directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacAppData {
    /// What could not be removed, each with why.
    pub left: Vec<String>,
    /// Why the settings the system holds and the saved keys were not touched, when they were not.
    pub skipped: Option<String>,
    /// The paired machines whose Keychain credentials could not be removed while another profile
    /// still has data, so a later run knows which items to try again.
    pub failed_machines: Vec<String>,
}

impl MacAppData {
    fn keep(&mut self, what: &str, result: Result<()>) {
        if let Err(error) = result {
            self.left.push(format!("{what}: {error}"));
        }
    }
}

/// The file an uninstall leaves in the data directory for the next one: the paired machines whose
/// Keychain item could not be removed.
pub const UNINSTALL_RETRY_FILE: &str = "uninstall-machines.json";

/// Whether `layout.data` is the profile's own data directory below `base`, decided before
/// anything is deleted.
pub fn is_own_data(layout: &Layout, base: &Path) -> bool {
    let own = data_directory(layout.profile, Some(base.to_path_buf()));
    own.is_ok_and(|own| same_place(&layout.data, &own))
}

/// Removes what the Mac app of `layout`'s profile keeps outside the data directory. It does
/// nothing on another system, or when `own_data` is false (the data directory of `layout` is not
/// the profile's own below `base`, decided before deletion, so a test or a script with a folder
/// of its own must not reach the real app's settings). `defaults` and `security` run only when
/// the home folder of `layout` is the account's own. The voice provider keys and the access to
/// paired machines are each one Keychain service for both profiles, so a service is emptied only
/// when no other profile has data left. While one has, the voice keys stay, and of the paired
/// access only the items of `machines`, the ids of the machines this profile paired with, go.
///
/// Every item is tried whatever happens to the one before it; what stayed is in the answer.
#[must_use]
pub fn remove_mac_app_data(
    layout: &Layout,
    base: &Path,
    own_data: bool,
    commands: &impl Commands,
    machines: Option<&[String]>,
) -> MacAppData {
    let mut outcome = MacAppData::default();
    if layout.system != System::Macos || !own_data {
        return outcome;
    }
    let id = layout.profile.macos_app_id;
    let account = own_home(layout, commands);
    if account.is_ok() {
        outcome.keep("the app's settings", forget_preferences(id, commands));
    }
    for place in places(&layout.home.join("Library"), id) {
        outcome.keep(&place.display().to_string(), remove(&place));
    }
    let keys = "the voice provider keys in the Keychain";
    let paired = "the access to paired machines in the Keychain";
    let other = other_profile_has_data(layout, base);
    if let Ok(home) = &account {
        if matches!(other, Ok(false)) {
            outcome.keep(
                keys,
                remove_items(home, commands, MAC_VOICE_KEY_SERVICE, None),
            );
            // All of its items, so `paired-engine` too, the account a pairing kept under no saved
            // machine would use.
            let all = remove_items(home, commands, PAIRED_CREDENTIAL_SERVICE, None);
            outcome.keep(paired, all);
        } else if let Some(machines) = machines {
            for machine in machines {
                let item = format!("{PAIRED_MACHINE_ACCOUNT_PREFIX}{machine}");
                let gone = remove_items(home, commands, PAIRED_CREDENTIAL_SERVICE, Some(&item));
                if gone.is_err() {
                    outcome.failed_machines.push(machine.clone());
                }
                outcome.keep(&format!("{paired} ({item})"), gone);
            }
        } else {
            // Which items are this profile's is in the file that could not be read.
            outcome.left.push(format!(
                "{paired}: left there, since the saved machines could not be read"
            ));
        }
    }
    if let Err(error) = other {
        outcome.keep(keys, Err(error));
    }
    outcome.skipped = account.err();
    outcome
}

/// The account's home folder, when it is the home of `layout`. `defaults` and `security` work on
/// the account's settings and Keychain whatever `HOME` says, so a run with another home (a test,
/// a script) must not reach them. The error says why they were left alone.
fn own_home(layout: &Layout, commands: &impl Commands) -> std::result::Result<PathBuf, String> {
    let why = match commands.account_home() {
        Ok(Some(account)) if same_place(&layout.home, &account) => return Ok(account),
        Ok(Some(account)) => format!(
            "the home folder of this run ({}) is not the account's ({})",
            layout.home.display(),
            account.display()
        ),
        Ok(None) => "the account has no home folder in the user database".to_owned(),
        Err(error) => format!("the user database could not be read ({})", error.kind()),
    };
    Err(format!(
        "The settings the system holds, the saved voice provider keys and the access to paired \
         machines were left alone: {why}."
    ))
}

/// Drops the preferences the system has cached, which it would write back otherwise. It answers
/// with a failure when the app has none, and the file is removed either way.
fn forget_preferences(id: &str, commands: &impl Commands) -> Result<()> {
    guard::require_name("bundle identifier", id)?;
    commands.run(DEFAULTS, &["delete", id]).map(drop)
}

/// The files and folders the system keeps for an application of identifier `id`.
fn places(library: &Path, id: &str) -> [PathBuf; 7] {
    [
        library.join("Preferences").join(format!("{id}.plist")),
        library.join("Caches").join(id),
        library.join("HTTPStorages").join(id),
        library
            .join("HTTPStorages")
            .join(format!("{id}.binarycookies")),
        library.join("Cookies").join(format!("{id}.binarycookies")),
        library.join("WebKit").join(id),
        library
            .join("Saved Application State")
            .join(format!("{id}.savedState")),
    ]
}

/// Resolves `path` through any symlinked ancestor, even when the folder itself is not on disk.
fn resolved_place(path: &Path) -> PathBuf {
    if let Ok(real) = canonicalize(path) {
        return real;
    }
    let mut missing = Vec::new();
    let mut current = path;
    while let Some(name) = current.file_name() {
        missing.push(name);
        let Some(parent) = current.parent() else {
            break;
        };
        if let Ok(mut real) = canonicalize(parent) {
            for part in missing.into_iter().rev() {
                real.push(part);
            }
            return real;
        }
        current = parent;
    }
    path.to_owned()
}

/// Whether two paths name one folder, even when it is not on disk yet.
fn same_place(one: &Path, other: &Path) -> bool {
    resolved_place(one) == resolved_place(other)
}

/// Whether another profile still has something in its data directory. Dev's folder is inside
/// prod's, so an empty one left by Dev alone does not count.
fn other_profile_has_data(layout: &Layout, base: &Path) -> Result<bool> {
    let directory = |profile| {
        data_directory(profile, Some(base.to_path_buf()))
            .map_err(|_| Error::Environment("the data folder"))
    };
    // Dev's folder is inside prod's, so each is judged by what is its own.
    let folders = PROFILES
        .into_iter()
        .map(directory)
        .collect::<Result<Vec<_>>>()?;
    for profile in PROFILES.iter().filter(|p| p.name != layout.profile.name) {
        match fs::read_dir(directory(profile)?) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    // What an uninstall kept is not the app's data, and needs no key.
                    let (name, path) = (entry.file_name(), entry.path());
                    // By the case of no ASCII letter, as the removal reads them.
                    let another_profile = folders
                        .iter()
                        .any(|folder| folder.as_os_str().eq_ignore_ascii_case(&path));
                    let kept = [PROJECTS_DIRECTORY, UNINSTALL_RETRY_FILE, FINDER_FILE]
                        .iter()
                        .any(|kept| name.eq_ignore_ascii_case(kept));
                    if !kept && !another_profile {
                        return Ok(true);
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(false)
}

/// Removes a file, a link (not what it points to) or a folder with everything in it.
fn remove(path: &Path) -> Result<()> {
    guard::require_path("application data", path)?;
    let removed = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Deletes the items of `service` (the one of `account`, when one is named) from the login
/// keychain below `home`, one item a call, until it has none. It never reads one.
fn remove_items(
    home: &Path,
    commands: &impl Commands,
    service: &str,
    account: Option<&str>,
) -> Result<()> {
    guard::require_name("Keychain service", service)?;
    let keychain = home.join(LOGIN_KEYCHAIN);
    let keychain = keychain
        .to_str()
        .ok_or(Error::Unrepresentable("home folder"))?;
    let refused = |detail: String| Error::Failed {
        step: "security delete-generic-password",
        detail,
    };
    let mut arguments = vec!["delete-generic-password", "-s", service];
    if let Some(account) = account {
        arguments.extend(["-a", account]);
    }
    arguments.push(keychain);
    for _ in 0..MOST_ITEMS {
        let output = commands.run(SECURITY, &arguments)?;
        if output.code == Some(NO_ITEM) {
            return Ok(());
        }
        if !output.success {
            return Err(refused(output.stderr));
        }
    }
    Err(refused("items are still there".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        commands::{
            CommandOutput,
            fake::{Recorder, ok},
        },
        layout::test_layout,
        testing::Scratch,
    };
    use soyeht_protocol::profile::{DEV, PROD};

    /// What `remove_mac_app_data` answers for the machines of [`ids`].
    fn removed(layout: &Layout, scratch: &Scratch, commands: &impl Commands) -> MacAppData {
        let base = base(scratch);
        let own = is_own_data(layout, &base);
        remove_mac_app_data(layout, &base, own, commands, Some(&ids()))
    }

    /// The machine this profile paired with.
    fn ids() -> Vec<String> {
        vec!["studio-id".to_owned()]
    }

    /// The call that deletes an item of `service` from the keychain of `layout`'s home.
    fn delete(layout: &Layout, service: &str) -> String {
        format!(
            "{SECURITY} delete-generic-password -s {service} {}",
            layout.home.join(LOGIN_KEYCHAIN).display()
        )
    }

    fn base(scratch: &Scratch) -> PathBuf {
        scratch.0.join("base")
    }

    /// A Mac layout of `profile`, its data where the profile keeps it below `base`, and a home
    /// with what both profiles' apps leave in the `Library`.
    fn rig(scratch: &Scratch, profile: &'static soyeht_protocol::profile::Profile) -> Layout {
        let mut layout = test_layout(System::Macos, &scratch.0);
        layout.profile = profile;
        layout.data = data_directory(profile, Some(base(scratch))).unwrap();
        for id in [PROD.macos_app_id, DEV.macos_app_id] {
            for place in places(&layout.home.join("Library"), id) {
                if place.extension().is_some_and(|e| e == "plist") {
                    fs::create_dir_all(place.parent().unwrap()).unwrap();
                    fs::write(place, "settings").unwrap();
                } else {
                    fs::create_dir_all(place.join("inside")).unwrap();
                }
            }
        }
        layout
    }

    /// What `security` answers when no item matches, in a language other than English.
    fn no_item() -> CommandOutput {
        CommandOutput {
            code: Some(NO_ITEM),
            stderr: "O item especificado não foi encontrado.".to_owned(),
            ..CommandOutput::default()
        }
    }

    /// A Keychain that holds `keys` items, on a machine where the layout's home is the account's.
    fn keychain(layout: &Layout, keys: usize) -> Recorder {
        let left = std::cell::Cell::new(keys);
        Recorder::answering(move |line| {
            if line[0] != SECURITY {
                return ok("");
            }
            if left.get() == 0 {
                return no_item();
            }
            left.set(left.get() - 1);
            ok("")
        })
        .with_account(&layout.home)
    }

    fn left(layout: &Layout, id: &str) -> usize {
        places(&layout.home.join("Library"), id)
            .iter()
            .filter(|place| place.exists())
            .count()
    }

    #[test]
    fn the_settings_web_storage_and_keys_of_the_profile_go_and_the_others_stay() {
        let scratch = Scratch::short("appdata");
        let layout = rig(&scratch, &PROD);
        let commands = keychain(&layout, 2);
        let outcome = removed(&layout, &scratch, &commands);
        assert_eq!(outcome, MacAppData::default());
        assert_eq!(left(&layout, PROD.macos_app_id), 0);
        assert_eq!(left(&layout, DEV.macos_app_id), 7);
        let voice = delete(&layout, MAC_VOICE_KEY_SERVICE);
        let paired = delete(&layout, PAIRED_CREDENTIAL_SERVICE);
        let lines = commands.lines();
        assert_eq!(lines[0], format!("{DEFAULTS} delete {}", PROD.macos_app_id));
        // Each service is emptied, the paired access whole: no item is named.
        assert_eq!(&lines[1..], [voice.clone(), voice.clone(), voice, paired]);
    }

    #[test]
    fn while_the_other_profile_has_data_only_the_access_to_this_ones_machines_goes() {
        let scratch = Scratch::short("appkeys");
        for (profile, other) in [(&PROD, &DEV), (&DEV, &PROD)] {
            let layout = rig(&scratch, profile);
            let kept = data_directory(other, Some(base(&scratch))).unwrap();
            fs::create_dir_all(&kept).unwrap();
            fs::write(kept.join("soyeht.db"), "rows").unwrap();
            let commands = keychain(&layout, 1);
            let outcome = removed(&layout, &scratch, &commands);
            assert_eq!(outcome, MacAppData::default());
            // One item is deleted, and the next call finds it gone. No service is emptied.
            let item = format!(
                "{SECURITY} delete-generic-password -s {PAIRED_CREDENTIAL_SERVICE} \
                 -a paired-machine-studio-id {}",
                layout.home.join(LOGIN_KEYCHAIN).display()
            );
            assert_eq!(
                commands.lines()[1..],
                [item.clone(), item],
                "{}",
                profile.name
            );
            assert_eq!(left(&layout, profile.macos_app_id), 0);
            fs::remove_dir_all(base(&scratch)).unwrap();
        }
    }

    #[test]
    fn project_folders_an_uninstall_kept_are_not_data_that_needs_the_keys() {
        let scratch = Scratch::short("appprojects");
        for (profile, other) in [(&PROD, &DEV), (&DEV, &PROD)] {
            let layout = rig(&scratch, profile);
            let kept = data_directory(other, Some(base(&scratch))).unwrap();
            fs::create_dir_all(kept.join(PROJECTS_DIRECTORY).join("site")).unwrap();
            let commands = keychain(&layout, 0);
            let outcome = removed(&layout, &scratch, &commands);
            assert_eq!(outcome, MacAppData::default());
            // The settings, then in each service the one lookup that finds nothing.
            assert_eq!(commands.lines().len(), 3, "{}", profile.name);
            fs::remove_dir_all(base(&scratch)).unwrap();
        }
    }

    #[test]
    fn finder_ds_store_alone_in_other_profile_does_not_keep_service_keychain_items() {
        let scratch = Scratch::short("appdsstore");
        let layout = rig(&scratch, &DEV);
        let prod = data_directory(&PROD, Some(base(&scratch))).unwrap();
        fs::create_dir_all(&prod).unwrap();
        fs::write(prod.join(FINDER_FILE), "finder").unwrap();
        let commands = keychain(&layout, 0);
        assert_eq!(removed(&layout, &scratch, &commands), MacAppData::default());
        assert_eq!(commands.lines().len(), 3);
    }

    #[test]
    fn a_data_directory_of_its_own_and_other_systems_reach_nothing() {
        let scratch = Scratch::short("appcustom");
        let mut layout = rig(&scratch, &PROD);
        layout.data = scratch.0.join("next-elsewhere");
        let commands = keychain(&layout, 1);
        let mut outcomes = vec![removed(&layout, &scratch, &commands)];
        for system in [System::Linux, System::Windows] {
            let mut layout = rig(&scratch, &PROD);
            layout.system = system;
            outcomes.push(removed(&layout, &scratch, &commands));
        }
        assert_eq!(outcomes, vec![MacAppData::default(); 3]);
        assert!(commands.lines().is_empty());
        assert_eq!(left(&layout, PROD.macos_app_id), 7);
    }

    #[test]
    fn a_home_that_is_not_the_accounts_reaches_neither_the_settings_nor_the_keychain() {
        let scratch = Scratch::short("appaccount");
        let layout = rig(&scratch, &PROD);
        let elsewhere = scratch.0.join("account");
        fs::create_dir_all(&elsewhere).unwrap();
        for commands in [
            Recorder::default().with_account(&elsewhere),
            Recorder::default(),
        ] {
            let outcome = removed(&layout, &scratch, &commands);
            assert!(commands.lines().is_empty(), "{:?}", commands.lines());
            assert!(outcome.left.is_empty(), "{:?}", outcome.left);
            let skipped = outcome.skipped.unwrap_or_default();
            assert!(skipped.contains("were left alone"), "{skipped}");
        }
        // What is below the run's own home is its to remove.
        assert_eq!(left(&layout, PROD.macos_app_id), 0);
    }

    #[test]
    fn a_keychain_that_refuses_is_said_after_everything_else_was_removed() {
        let scratch = Scratch::short("apprefuse");
        let layout = rig(&scratch, &PROD);
        let commands = Recorder::answering(|line| {
            if line[0] == SECURITY {
                CommandOutput {
                    code: Some(36),
                    stderr: "User interaction is not allowed.".to_owned(),
                    ..CommandOutput::default()
                }
            } else {
                ok("")
            }
        })
        .with_account(&layout.home);
        let outcome = removed(&layout, &scratch, &commands);
        let left_behind = outcome.left.join("\n");
        assert!(left_behind.contains("voice provider keys"), "{left_behind}");
        assert!(left_behind.contains("paired machines"), "{left_behind}");
        assert!(left_behind.contains("not allowed"), "{left_behind}");
        assert_eq!(left(&layout, PROD.macos_app_id), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_removed_and_what_it_points_to_is_not() {
        let scratch = Scratch::short("applink");
        let layout = rig(&scratch, &PROD);
        let outside = scratch.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious"), "x").unwrap();
        let caches = layout.home.join("Library/Caches").join(PROD.macos_app_id);
        fs::remove_dir_all(&caches).unwrap();
        std::os::unix::fs::symlink(&outside, &caches).unwrap();
        let outcome = removed(&layout, &scratch, &keychain(&layout, 0));
        assert_eq!(outcome, MacAppData::default());
        assert!(fs::symlink_metadata(&caches).is_err());
        assert!(outside.join("precious").is_file());
    }
}
