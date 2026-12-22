//! `--remove-app`: what is left of the app itself once its services and data are gone. On a Mac
//! it is the bundle this program runs from, which goes to the Trash; with the AppImage it is the
//! folder the programs were copied to (ADR 0121). A package's files belong to the package manager
//! and the Windows programs to their installer, so there is nothing to remove for them.

use crate::args::invalid;
use soyeht_cli::Result;
use soyeht_service::{Commands, Layout, System, guard};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The folder below the data base that `packaging/linux/AppRun` copies the programs into.
const APPIMAGE_FOLDER: &str = "soyeht-next-appimage";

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
    /// Whether something was removed.
    pub(super) fn remove(&self, commands: &impl Commands) -> Result<bool> {
        match self {
            Self::Bundle(bundle) => {
                let path = bundle
                    .to_str()
                    .ok_or_else(|| invalid("The app's path is not text"))?;
                // The system's own tool, so the person can put the app back from the Trash.
                let output = commands.run("/usr/bin/trash", &[path])?;
                if output.success {
                    Ok(true)
                } else {
                    Err(invalid("The app could not be moved to the Trash"))
                }
            }
            Self::CopiedPrograms(folder) => {
                // A link is not followed: only the folder AppRun made is removed.
                if !fs::symlink_metadata(folder)?.is_dir() {
                    return Ok(false);
                }
                fs::remove_dir_all(folder)?;
                Ok(true)
            }
        }
    }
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
