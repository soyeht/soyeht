//! What the Mac app keeps outside the data directory, which `soyeht uninstall --delete-data`
//! removes too (ADR 0118): its preferences (the settings), the storage of its web panes (cookies,
//! local storage, caches), its saved window state, and the voice provider keys it put in the
//! Keychain. On Linux and Windows all of this is inside the data directory, which goes with it.
//!
//! Every path is named after the profile's bundle identifier, below the person's `Library`, and
//! carries "next" ([`guard`]). The dictation models are not among them: the downloader keeps them
//! in a cache folder that is not the app's own name, which another application may use.

use crate::{
    commands::Commands,
    error::{Error, Result},
    guard,
    layout::Layout,
    system::System,
};
use soyeht_platform::fs::canonicalize;
use soyeht_protocol::{
    data_directory::data_directory,
    profile::{MAC_VOICE_KEY_SERVICE, PROFILES},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The system's tools, by their full path: the person's `PATH` must not choose them.
const DEFAULTS: &str = "/usr/bin/defaults";
const SECURITY: &str = "/usr/bin/security";
/// More keys than the app can have saved; past it the Keychain answers something unexpected.
const MOST_KEYS: usize = 64;
/// What `security` says when no item is left.
const NO_ITEM: &str = "could not be found";

/// Removes what the Mac app of `layout`'s profile keeps outside the data directory. It does
/// nothing on another system, or when the data directory of `layout` is not the profile's own
/// below `base` (a test or a script with a folder of its own must not reach the real app's
/// settings). The voice provider keys are shared by both profiles, so they go only when no other
/// profile has data left.
///
/// Every item is tried whatever happens to the one before it.
///
/// # Errors
/// The first failure: [`Error::Io`] for a file that cannot be removed, [`Error::Failed`] when the
/// Keychain refuses, [`Error::Legacy`] for a place that is not the app's own.
pub fn remove_mac_app_data(layout: &Layout, base: &Path, commands: &impl Commands) -> Result<()> {
    if layout.system != System::Macos {
        return Ok(());
    }
    let own = data_directory(layout.profile, Some(base.to_path_buf()))
        .map_err(|_| Error::Environment("the data folder"))?;
    if !same_place(&layout.data, &own) {
        return Ok(());
    }
    let id = layout.profile.macos_app_id;
    let mut first = None;
    let mut keep_first = |result: Result<()>| {
        if let Err(error) = result {
            first.get_or_insert(error);
        }
    };
    // The preferences are cached by the system, which writes them back unless it is told. It
    // answers with a failure when the app has none, and the file is removed below either way.
    keep_first(commands.run(DEFAULTS, &["delete", id]).map(drop));
    let library = layout.home.join("Library");
    for place in places(&library, id) {
        keep_first(remove(&place));
    }
    if !other_profile_has_data(layout, base)? {
        keep_first(remove_keys(commands));
    }
    first.map_or(Ok(()), Err)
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

/// Whether two paths name one folder. A folder that is gone (the data just deleted) is compared as
/// written.
fn same_place(one: &Path, other: &Path) -> bool {
    match (canonicalize(one), canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

/// Whether another profile still has something in its data directory. Dev's folder is inside
/// prod's, so an empty one left by Dev alone does not count.
fn other_profile_has_data(layout: &Layout, base: &Path) -> Result<bool> {
    for profile in PROFILES.iter().filter(|p| p.name != layout.profile.name) {
        let directory = data_directory(profile, Some(base.to_path_buf()))
            .map_err(|_| Error::Environment("the data folder"))?;
        match fs::read_dir(&directory) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    return Ok(true);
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

/// Deletes the provider keys, one item a call, until the Keychain has none. It never reads one.
fn remove_keys(commands: &impl Commands) -> Result<()> {
    let refused = |detail: String| Error::Failed {
        step: "security delete-generic-password",
        detail,
    };
    for _ in 0..MOST_KEYS {
        let output = commands.run(
            SECURITY,
            &["delete-generic-password", "-s", MAC_VOICE_KEY_SERVICE],
        )?;
        if !output.success {
            return if output.stderr.contains(NO_ITEM) {
                Ok(())
            } else {
                Err(refused(output.stderr))
            };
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

    fn no_item() -> CommandOutput {
        CommandOutput {
            success: false,
            stdout: String::new(),
            stderr: "The specified item could not be found in the keychain.".to_owned(),
        }
    }

    /// A Keychain that holds `keys` items.
    fn keychain(keys: usize) -> Recorder {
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
        let commands = keychain(2);
        remove_mac_app_data(&layout, &base(&scratch), &commands).unwrap();
        assert_eq!(left(&layout, PROD.macos_app_id), 0);
        assert_eq!(left(&layout, DEV.macos_app_id), 7);
        let delete_key = format!("{SECURITY} delete-generic-password -s {MAC_VOICE_KEY_SERVICE}");
        let lines = commands.lines();
        assert_eq!(lines[0], format!("{DEFAULTS} delete {}", PROD.macos_app_id));
        assert_eq!(
            &lines[1..],
            [delete_key.clone(), delete_key.clone(), delete_key]
        );
    }

    #[test]
    fn the_shared_keys_stay_while_the_other_profile_has_data() {
        let scratch = Scratch::short("appkeys");
        for (profile, other) in [(&PROD, &DEV), (&DEV, &PROD)] {
            let layout = rig(&scratch, profile);
            let kept = data_directory(other, Some(base(&scratch))).unwrap();
            fs::create_dir_all(&kept).unwrap();
            fs::write(kept.join("soyeht.db"), "rows").unwrap();
            let commands = keychain(1);
            remove_mac_app_data(&layout, &base(&scratch), &commands).unwrap();
            assert_eq!(commands.lines().len(), 1, "{}", profile.name);
            assert_eq!(left(&layout, profile.macos_app_id), 0);
            fs::remove_dir_all(base(&scratch)).unwrap();
        }
    }

    #[test]
    fn a_data_directory_of_its_own_and_other_systems_reach_nothing() {
        let scratch = Scratch::short("appcustom");
        let mut layout = rig(&scratch, &PROD);
        layout.data = scratch.0.join("next-elsewhere");
        let commands = keychain(1);
        remove_mac_app_data(&layout, &base(&scratch), &commands).unwrap();
        for system in [System::Linux, System::Windows] {
            let mut layout = rig(&scratch, &PROD);
            layout.system = system;
            remove_mac_app_data(&layout, &base(&scratch), &commands).unwrap();
        }
        assert!(commands.lines().is_empty());
        assert_eq!(left(&layout, PROD.macos_app_id), 7);
    }

    #[test]
    fn a_keychain_that_refuses_is_said_after_everything_else_was_removed() {
        let scratch = Scratch::short("apprefuse");
        let layout = rig(&scratch, &PROD);
        let commands = Recorder::answering(|line| {
            if line[0] == SECURITY {
                CommandOutput {
                    success: false,
                    stdout: String::new(),
                    stderr: "User interaction is not allowed.".to_owned(),
                }
            } else {
                ok("")
            }
        });
        let error = remove_mac_app_data(&layout, &base(&scratch), &commands).unwrap_err();
        assert!(error.to_string().contains("not allowed"), "{error}");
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
        remove_mac_app_data(&layout, &base(&scratch), &keychain(0)).unwrap();
        assert!(fs::symlink_metadata(&caches).is_err());
        assert!(outside.join("precious").is_file());
    }
}
