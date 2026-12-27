//! `--remove-app`: what is left of the app itself once its services and data are gone. On a Mac
//! it is the bundle this program runs from, which goes to the Trash; with the AppImage it is the
//! folder the programs were copied to (ADR 0121). A package's files belong to the package manager
//! and the Windows programs to their installer, so there is nothing to remove for them.

use crate::args::invalid;
use soyeht_cli::Result;
use soyeht_protocol::data_directory::APPIMAGE_FOLDER;
use soyeht_service::{Commands, Layout, System, guard};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// How the AppImage runtime names a folder it unpacks itself into.
const EXTRACTED_PREFIX: &str = "appimage_extracted_";
/// A file that only this product's AppImage unpacks. A path inside the package, not an
/// identifier of this machine.
const EXTRACTED_MARKER: &str = "usr/lib/soyeht/BUILD_ID";
/// The variable the runtime gives what it starts, naming the folder it unpacked into.
const EXTRACTED_VARIABLE: &str = "APPDIR";

/// Removes, below `temporary`, what an AppImage of this product unpacked and left there: where it
/// cannot mount, its runtime unpacks and removes the folder when the program ends, which a kill
/// of the whole control group (a logout, a shutdown) prevents. A folder that a process of this
/// person still uses is left, to its runtime: the window of another profile may be such a
/// process, and so may this run. Returns what could not be removed.
// Known limit: an AppImage starting or still unpacking during an uninstall can lose its folder.
pub(super) fn forget_extracted(temporary: &[PathBuf]) -> Vec<String> {
    forget_unused(temporary, || {
        soyeht_platform::process::places_of_own_processes(EXTRACTED_VARIABLE)
    })
}

/// [`forget_extracted`], with what says where the processes of this person are from. When that
/// cannot be said, nothing is removed and each folder is returned.
fn forget_unused(
    temporary: &[PathBuf],
    places: impl FnOnce() -> io::Result<Vec<PathBuf>>,
) -> Vec<String> {
    let mut found = Vec::new();
    for folder in temporary {
        match fs::read_dir(folder) {
            Ok(entries) => found.extend(
                entries
                    // ignored: an entry that cannot be listed is left where it is.
                    .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                    .filter(|path| unpacked_here(path)),
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                soyeht_platform::log::failure("uninstall.temporary_unreadable", &error);
            }
        }
    }
    let mut left = Vec::new();
    if found.is_empty() {
        return left;
    }
    // The programs run from the copy of them, not from the unpacked folder: what names it is the
    // environment they were started with. A program run from inside it is caught by its file.
    let used = match places() {
        Ok(places) => places
            .iter()
            .map(|place| resolved(place))
            .collect::<Vec<_>>(),
        // Not knowing what is in use, nothing is removed, and the person is told what stayed.
        Err(error) => {
            soyeht_platform::log::failure("uninstall.processes_unreadable", &error);
            left.extend(found.iter().map(|path| {
                format!(
                    "the folder the AppImage unpacked, {} (the running programs could not all be read)",
                    path.display()
                )
            }));
            return left;
        }
    };
    for path in found {
        let folder = resolved(&path);
        if used.iter().any(|place| place.starts_with(&folder)) {
            continue;
        }
        match fs::remove_dir_all(&path) {
            Ok(()) => {}
            // ignored: its runtime was removing it at the same time.
            Err(_) if !path.exists() => {}
            Err(error) => left.push(format!(
                "the folder the AppImage unpacked, {} ({})",
                path.display(),
                error.kind()
            )),
        }
    }
    left
}

/// `path` as the system names it, or as given when it cannot be resolved (it is gone).
fn resolved(path: &Path) -> PathBuf {
    soyeht_platform::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Whether `path` is a folder of this person that this product's AppImage unpacked into. A link
/// is never one, and `/tmp` is shared: another account's folder is not ours to look into.
fn unpacked_here(path: &Path) -> bool {
    let named = path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(EXTRACTED_PREFIX));
    named
        && fs::symlink_metadata(path)
            .is_ok_and(|found| found.is_dir() && soyeht_platform::fs::owned_by_current_user(&found))
        && fs::symlink_metadata(path.join(EXTRACTED_MARKER)).is_ok_and(|found| found.is_file())
}

/// The files of the app that this run removes.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AppFiles {
    Bundle(PathBuf),
    CopiedPrograms(PathBuf),
}

/// What `--remove-app` removes for the program at `executable`, decided before anything changes.
/// `base` is the system's folder for application data.
///
/// # Errors
/// On a Mac, a program that is not inside the app of this profile: nothing else may be moved.
pub(super) fn plan(
    layout: &Layout,
    commands: &impl Commands,
    base: &Path,
    executable: &Path,
) -> Result<Option<AppFiles>> {
    let executable = soyeht_platform::fs::canonicalize(executable)?;
    match layout.system {
        System::Macos => {
            let bundle = bundle_of(&executable).ok_or_else(|| {
                invalid("--remove-app: this program is not inside the Soyeht app")
            })?;
            guard::require_programs("app", bundle)?;
            if bundle_id(commands, bundle)?.as_deref() != Some(layout.profile.macos_app_id) {
                return Err(invalid(
                    "--remove-app: the app around this program is not this profile's",
                ));
            }
            Ok(Some(AppFiles::Bundle(bundle.to_owned())))
        }
        System::Linux => {
            let folder = base.join(APPIMAGE_FOLDER);
            let copied = match soyeht_platform::fs::canonicalize(&folder) {
                Ok(folder) => executable.parent() == Some(folder.join("programs").as_path()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            Ok(copied.then_some(AppFiles::CopiedPrograms(folder)))
        }
        System::Windows => Ok(None),
    }
}

impl AppFiles {
    /// Whether something was removed, and why it stayed when another profile still uses it.
    pub(super) fn remove(
        &self,
        layout: &Layout,
        base: &Path,
        commands: &impl Commands,
    ) -> Result<(bool, Option<String>)> {
        self.remove_checking(layout, base, commands, process_exe)
    }

    pub(super) fn remove_checking(
        &self,
        layout: &Layout,
        base: &Path,
        commands: &impl Commands,
        exe_of: impl Fn(u32) -> Option<PathBuf>,
    ) -> Result<(bool, Option<String>)> {
        match self {
            Self::Bundle(bundle) => {
                let path = bundle
                    .to_str()
                    .ok_or_else(|| invalid("The app's path is not text"))?;
                // The system's own tool, so the person can put the app back from the Trash.
                let output = commands.run("/usr/bin/trash", &[path])?;
                if output.success {
                    Ok((true, None))
                } else {
                    Err(invalid("The app could not be moved to the Trash"))
                }
            }
            Self::CopiedPrograms(folder) => {
                // A link is not followed: only the folder AppRun made is removed.
                if !fs::symlink_metadata(folder)?.is_dir() {
                    return Ok((false, None));
                }
                if let Some(other) = other_profile_using(layout, base, folder, exe_of) {
                    return Ok((
                        false,
                        Some(format!(
                            "the copied programs in {} were kept because the {other} profile still uses them",
                            folder.display()
                        )),
                    ));
                }
                fs::remove_dir_all(folder)?;
                Ok((true, None))
            }
        }
    }
}

/// The name of another profile that still uses the copied programs in `folder`: a registered
/// systemd unit of it points in there, or a running program of it (engine, supervisor or open
/// window) runs from there. The folder of the programs is not enough to look at: an update moves
/// the old ones aside while they run.
fn other_profile_using(
    layout: &Layout,
    base: &Path,
    folder: &Path,
    exe_of: impl Fn(u32) -> Option<PathBuf>,
) -> Option<&'static str> {
    let folder = resolved(folder);
    let unit_dir =
        soyeht_platform::program::unit::user_directory(&layout.home, layout.config_home.as_deref());
    for profile in soyeht_protocol::profile::PROFILES
        .iter()
        .filter(|profile| profile.name != layout.profile.name)
    {
        for unit in [profile.engine_systemd_unit, profile.ptyd_systemd_unit] {
            match fs::read_to_string(unit_dir.join(unit)) {
                Ok(text) => {
                    if soyeht_platform::program::unit::program_of(&text)
                        .is_some_and(|program| resolved(Path::new(&program)).starts_with(&folder))
                    {
                        return Some(profile.name);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    soyeht_platform::log::failure("uninstall.unit_unreadable", &error);
                    return Some(profile.name);
                }
            }
        }
        let Ok(other_data) =
            soyeht_protocol::data_directory::data_directory(profile, Some(base.to_path_buf()))
        else {
            continue;
        };
        let mut other_layout = layout.clone();
        other_layout.profile = profile;
        other_layout.data = other_data;
        if running_from(&other_layout, &folder, &exe_of) {
            return Some(profile.name);
        }
    }
    None
}

fn running_from(layout: &Layout, folder: &Path, exe_of: &impl Fn(u32) -> Option<PathBuf>) -> bool {
    let mut pids = Vec::new();
    for lock in [
        soyeht_platform::fs::PTYD_LOCK,
        soyeht_platform::fs::ENGINE_LOCK,
    ] {
        if let Ok(Some(pid)) = soyeht_platform::fs::singleton_process(&layout.data, lock) {
            pids.push(pid);
        }
    }
    if let Ok(windows) = super::open_windows(layout, 0) {
        pids.extend(windows);
    }
    pids.into_iter()
        .any(|pid| exe_of(pid).is_some_and(|exe| resolved(&exe).starts_with(folder)))
}

fn process_exe(pid: u32) -> Option<PathBuf> {
    // ignored: a process that ended or cannot be inspected is skipped here.
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The folder of the programs of this profile's app, when the program at `executable` is one of
/// them. A Mac's uninstall runs two of them for the power helper.
pub(super) fn programs_of(
    layout: &Layout,
    commands: &impl Commands,
    executable: &Path,
) -> Result<Option<PathBuf>> {
    let executable = soyeht_platform::fs::canonicalize(executable)?;
    let Some(bundle) = bundle_of(&executable) else {
        return Ok(None);
    };
    guard::require_programs("app", bundle)?;
    let ours = bundle_id(commands, bundle)?.as_deref() == Some(layout.profile.macos_app_id);
    Ok(executable.parent().filter(|_| ours).map(Path::to_owned))
}

/// The `X.app` of `X.app/Contents/MacOS/<program>`.
fn bundle_of(executable: &Path) -> Option<&Path> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let shaped = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    shaped.then_some(bundle)
}

/// The bundle identifier its `Info.plist` names, read by the system (the file may be binary).
fn bundle_id(commands: &impl Commands, bundle: &Path) -> Result<Option<String>> {
    let plist = bundle.join("Contents").join("Info.plist");
    let Some(plist) = plist.to_str() else {
        return Ok(None);
    };
    let output = commands.run(
        "/usr/bin/plutil",
        &["-extract", "CFBundleIdentifier", "raw", "-o", "-", plist],
    )?;
    Ok(output.success.then(|| output.stdout.trim().to_owned()))
}

#[cfg(test)]
mod tests;
